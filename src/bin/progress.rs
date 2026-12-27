//! A single status line for terminals, or rate-limited, line-oriented
//! diagnostics for operators who explicitly opt in. No paths or cell data.
use std::fmt::{self, Write as _};
use std::io::{self, Write};
use std::time::{Duration, Instant};

use reconcile::{Phase, Progress, StorageMonitor};

pub(super) struct Reporter<'a> {
    monitor: Option<&'a StorageMonitor>,
    interactive: bool,
    start: Instant,
    last: Option<(&'static str, bool, Instant)>,
}

impl<'a> Reporter<'a> {
    pub(super) fn new(monitor: Option<&'a StorageMonitor>, interactive: bool) -> Self {
        Self {
            monitor,
            interactive,
            start: Instant::now(),
            last: None,
        }
    }

    /// Only HTML has a row/byte limit. Its final count can be lower than
    /// the number of matching differences even when export succeeds.
    pub(super) fn update(&mut self, p: Progress, html_matches: Option<u64>) {
        if !self.interactive && self.monitor.is_none() {
            return;
        }
        let (stage, unit) = match p.phase {
            Phase::ReadLeft => ("读取原表", "字节"),
            Phase::ReadRight => ("读取新表", "字节"),
            Phase::Merge => {
                let inputs = p.left_rows.saturating_add(p.right_rows);
                if p.done < p.total.saturating_sub(inputs) {
                    ("合并排序段", "次记录访问")
                } else {
                    ("对齐记录", "次记录访问")
                }
            }
            Phase::Export if html_matches.is_some() => ("写入 HTML", "条"),
            Phase::Export => ("写入 CSV", "条"),
        };
        let end = p.done == p.total;
        // A terminal hangup can close stderr. A failed diagnostic should
        // never interrupt publication or prevent normal workspace cleanup.
        let Some(monitor) = self.monitor else {
            let stage = match p.phase {
                Phase::Export => "写入结果",
                Phase::Merge => "对齐记录",
                _ => stage,
            };
            if end {
                let _ = write!(io::stderr(), "\r{stage} 收尾中    ");
            } else {
                let percent = (p.fraction() * 100.0).min(99.9);
                let _ = write!(io::stderr(), "\r{stage} {percent:>5.1}%    ");
            }
            return;
        };
        let now = Instant::now();
        if let Some((label, finished, last)) = self.last
            && label == stage
            && (finished || (!end && now.duration_since(last) < Duration::from_secs(1)))
        {
            return;
        }
        self.last = Some((stage, end, now));
        let usage = monitor.snapshot();
        let elapsed = now.duration_since(self.start).as_secs_f64();
        let mut log = format!(
            "[{elapsed:.1}s] {stage} {}/{} {unit}  原表 {} 行  新表 {} 行  临时 {}  峰值 {}",
            p.done,
            p.total,
            p.left_rows,
            p.right_rows,
            Size(usage.temporary_bytes),
            Size(usage.peak_bytes)
        );
        if let Some(free) = usage.available_bytes {
            let _ = write!(log, "  工作盘可用 {}", Size(free));
        }
        if end && let Some(total) = html_matches.filter(|&n| n > p.done) {
            let _ = write!(log, "  共 {total} 条，仅收录前 {} 条", p.done);
        }
        log.push_str(if end { "  收尾中\n" } else { "\n" });
        let _ = io::stderr().write_all(log.as_bytes());
    }

    pub(super) fn finish(&self) {
        if let Some(monitor) = self.monitor {
            let _ = writeln!(
                io::stderr(),
                "[{:.1}s] 对账完成  临时峰值 {} B",
                self.start.elapsed().as_secs_f64(),
                monitor.snapshot().peak_bytes
            );
        } else if self.interactive {
            let _ = writeln!(io::stderr(), "\r对账完成                 ");
        }
    }
}

struct Size(u64);

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            n if n >= 1 << 30 => write!(f, "{:.2} GiB", n as f64 / (1_u64 << 30) as f64),
            n if n >= 1 << 20 => write!(f, "{:.1} MiB", n as f64 / (1_u64 << 20) as f64),
            n => write!(f, "{n} B"),
        }
    }
}
