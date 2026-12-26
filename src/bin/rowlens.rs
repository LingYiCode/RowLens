//! Batch client. Machine-readable output goes to stdout, progress to stderr.
use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum};
use reconcile::{Input, Kind, Options, Phase, Progress, Summary, compare, preview};
use rowlens::{report, sample};

#[derive(Parser)]
#[command(name = "rowlens", version, about = "行鉴 · 本地 CSV / TSV 大表对账", long_about = None)]
struct Client {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 预览列名、文件大小、分隔符和少量记录
    Inspect {
        file: PathBuf,
        #[arg(short, long, value_enum, default_value_t = Separator::Auto)]
        delimiter: Separator,
        #[arg(short, long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(0..=100))]
        rows: u32,
    },
    /// 按键对齐两份表，以原表为基准
    #[command(
        after_help = "示例  rowlens compare before.csv after.csv -k 订单号 -k 明细编号 --csv diff.csv"
    )]
    Compare {
        /// 原表
        before: PathBuf,
        /// 新表
        after: PathBuf,
        /// 用于匹配的列名。多列键重复传入 -k
        #[arg(short, long = "key", required = true, action = clap::ArgAction::Append)]
        keys: Vec<String>,
        #[arg(long, value_enum, default_value_t = Separator::Auto)]
        left_delimiter: Separator,
        #[arg(long, value_enum, default_value_t = Separator::Auto)]
        right_delimiter: Separator,
        #[command(flatten)]
        params: Params,
    },
    /// 用内置的两份订单样例运行对账
    Demo {
        #[command(flatten)]
        params: Params,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Separator {
    Auto,
    Comma,
    Tab,
    Semicolon,
    Pipe,
}

impl Separator {
    fn input(self, path: PathBuf) -> Input {
        Input {
            path,
            delimiter: match self {
                Self::Auto => None,
                Self::Comma => Some(b','),
                Self::Tab => Some(b'\t'),
                Self::Semicolon => Some(b';'),
                Self::Pipe => Some(b'|'),
            },
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Category {
    Added,
    Removed,
    Changed,
    Conflict,
}

impl From<Category> for Kind {
    fn from(category: Category) -> Self {
        match category {
            Category::Added => Self::Added,
            Category::Removed => Self::Removed,
            Category::Changed => Self::Changed,
            Category::Conflict => Self::Conflict,
        }
    }
}

#[derive(Args)]
struct Params {
    /// 完整导出差异记录，不覆盖已有文件
    #[arg(long, value_name = "PATH")]
    csv: Option<PathBuf>,
    /// 导出自包含离线报告（最多 5000 条，数据上限 16 MiB）
    #[arg(long, value_name = "PATH")]
    html: Option<PathBuf>,
    /// 仅将指定类别写入导出文件，汇总仍涵盖全部记录
    #[arg(long, value_enum)]
    kind: Option<Category>,
    /// 排序缓冲区预算（MiB），另需解析、索引与 I/O 缓冲
    #[arg(long, default_value_t = 48, value_parser=clap::value_parser!(u32).range(1..=1024))]
    memory_mib: u32,
    /// 临时工作目录，默认使用系统临时目录
    #[arg(long)]
    temp_dir: Option<PathBuf>,
    /// 输出 JSON 汇总，便于脚本处理
    #[arg(long)]
    json: bool,
    /// 若存在差异或待确认记录，输出结果后以状态码 1 退出
    #[arg(long)]
    fail_on_diff: bool,
}

fn check_output(path: &Path) -> Result<PathBuf> {
    ensure!(
        !path.try_exists()? && !path.is_symlink(),
        "目标已存在，请使用新文件名：{}",
        path.display()
    );
    let name = path.file_name().context("请指定导出文件名")?;
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure!(dir.is_dir(), "找不到导出目录：{}", dir.display());
    // Resolve the existing parent only. The file itself must not exist yet.
    let destination = dir.canonicalize()?.join(name);
    #[cfg(any(windows, target_os = "macos"))]
    let destination = PathBuf::from(destination.to_string_lossy().to_lowercase());
    Ok(destination)
}

fn print_summary(s: &Summary, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if json {
        serde_json::to_writer(&mut out, s)?;
        writeln!(out)?;
    } else {
        writeln!(
            out,
            "原表 {} 行    新表 {} 行    相同 {} 行",
            s.left_rows, s.right_rows, s.unchanged
        )?;
        writeln!(
            out,
            "新增 {}    删除 {}    修改 {}    待确认 {} 条源记录",
            s.added, s.removed, s.changed, s.conflicts
        )?;
    }
    Ok(())
}

fn run(mut options: Options, params: Params) -> Result<ExitCode> {
    ensure!(
        params.kind.is_none() || params.csv.is_some() || params.html.is_some(),
        "--kind 需要同时指定 --csv 或 --html"
    );
    let csv = params.csv.as_deref().map(check_output).transpose()?;
    let html = params.html.as_deref().map(check_output).transpose()?;
    if let (Some(csv), Some(html)) = (csv, html) {
        ensure!(csv != html, "两种导出需要不同文件名");
    }
    options.temp_dir = params.temp_dir;
    options.memory_mib = params.memory_mib as usize;
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    ctrlc::set_handler(move || signal.store(true, Ordering::Relaxed))
        .context("无法监听中断信号")?;
    let interactive = io::stderr().is_terminal() && !params.json;
    let progress = |p: Progress| {
        if interactive {
            let label = match p.phase {
                Phase::ReadLeft => "读取原表",
                Phase::ReadRight => "读取新表",
                Phase::Merge => "对齐记录",
                Phase::Export => "写入结果",
            };
            eprint!("\r{label} {:>5.1}%    ", p.fraction() * 100.0);
        }
    };
    let data = compare(&options, &cancel, progress)?;
    let kind = params.kind.map(Kind::from);
    if let Some(output) = params.csv {
        data.export_csv(&output, kind, true, &cancel, progress)
            .with_context(|| format!("写入 CSV 失败，目标为 {}", output.display()))?;
    }
    if let Some(output) = params.html {
        report::export_html(&data, &output, kind, &cancel, progress)
            .with_context(|| format!("写入 HTML 失败，目标为 {}", output.display()))?;
    }
    if interactive {
        eprintln!("\r对账完成             ");
    }
    print_summary(&data.summary, params.json)?;
    Ok(
        if params.fail_on_diff && data.summary.total_differences() > 0 {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        },
    )
}

fn execute() -> Result<ExitCode> {
    match Client::parse().command {
        Command::Inspect {
            file,
            delimiter,
            rows,
        } => {
            let sample = preview(&delimiter.input(file), rows as usize)?;
            let mut out = io::stdout().lock();
            serde_json::to_writer_pretty(&mut out, &sample)?;
            writeln!(out)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Compare {
            before,
            after,
            keys,
            left_delimiter,
            right_delimiter,
            params,
        } => run(
            Options::new(
                left_delimiter.input(before),
                right_delimiter.input(after),
                keys,
            ),
            params,
        ),
        Command::Demo { params } => {
            let example = sample::create()?;
            run(
                Options::new(
                    Input::new(example.path().join(sample::BEFORE)),
                    Input::new(example.path().join(sample::AFTER)),
                    sample::KEYS.map(String::from).to_vec(),
                ),
                params,
            )
        }
    }
}

fn main() -> ExitCode {
    match execute() {
        Ok(code) => code,
        Err(err) => {
            if reconcile::storage_full(err.as_ref()) {
                eprintln!(
                    "行鉴：磁盘空间或配额不足。请释放空间，或用 --temp-dir 指定其他磁盘上的临时目录，并检查导出位置。\n{err}"
                );
            } else {
                eprintln!("行鉴：{err:#}");
            }
            match err.downcast_ref::<reconcile::Error>() {
                Some(reconcile::Error::Cancelled) => ExitCode::from(130),
                _ => ExitCode::from(2),
            }
        }
    }
}
