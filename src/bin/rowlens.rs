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
use reconcile::{
    ColumnPair, ColumnRules, ColumnScope, Comparison, Encoding, Input, Kind, Options, Phase,
    Progress, Summary, compare_with_rules, preview,
};
use rowlens::{report, sample};
use serde::Serialize;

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
        /// 输入编码。GBK 与 GB18030 使用同一解码器，BOM 必须与所选编码一致
        #[arg(long, value_enum, ignore_case = true, default_value_t = Charset::Utf8)]
        encoding: Charset,
        #[arg(short, long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(0..=100))]
        rows: u32,
    },
    /// 按键对齐两份表，以原表为基准
    #[command(
        after_help = "示例  rowlens compare before.csv after.csv -k 订单号 -k 明细编号 --csv diff.csv\n改名  rowlens compare old.csv new.csv -k 订单号 --map 订单号 单号 --ignore-left 旧批次 --json\n未指定的列按同名匹配。忽略同名列时，两侧各指定一次。异常记录的额外字段仍会保留。"
    )]
    Compare {
        /// 原表
        before: PathBuf,
        /// 新表
        after: PathBuf,
        /// 原表中用于匹配的列名。多列键重复传入 -k
        #[arg(short, long = "key", required = true, action = clap::ArgAction::Append)]
        keys: Vec<String>,
        #[arg(long, value_enum, default_value_t = Separator::Auto)]
        left_delimiter: Separator,
        #[arg(long, value_enum, default_value_t = Separator::Auto)]
        right_delimiter: Separator,
        /// 原表输入编码。gbk 是 gb18030 的别名
        #[arg(long, value_enum, ignore_case = true, default_value_t = Charset::Utf8)]
        left_encoding: Charset,
        /// 新表输入编码。两侧均须与各自的 BOM 一致
        #[arg(long, value_enum, ignore_case = true, default_value_t = Charset::Utf8)]
        right_encoding: Charset,
        #[command(flatten)]
        columns: ColumnArgs,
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
    fn input(self, path: PathBuf, charset: Charset) -> Input {
        Input {
            path,
            encoding: charset.into(),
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
enum Charset {
    #[value(name = "utf-8", alias = "utf8")]
    Utf8,
    #[value(name = "gb18030", alias = "gbk")]
    Gb18030,
    #[value(name = "big5")]
    Big5,
    #[value(name = "utf-16le", alias = "utf16le")]
    Utf16Le,
    #[value(name = "utf-16be", alias = "utf16be")]
    Utf16Be,
}

impl From<Charset> for Encoding {
    fn from(value: Charset) -> Self {
        match value {
            Charset::Utf8 => Self::Utf8,
            Charset::Gb18030 => Self::Gb18030,
            Charset::Big5 => Self::Big5,
            Charset::Utf16Le => Self::Utf16Le,
            Charset::Utf16Be => Self::Utf16Be,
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
struct ColumnArgs {
    /// 将原表列对应到改名的新表列，可重复
    #[arg(long = "map", value_names = ["LEFT", "RIGHT"], num_args = 2, action = clap::ArgAction::Append, allow_hyphen_values = true)]
    mappings: Vec<String>,
    /// 不比较指定的原表列，可重复
    #[arg(long = "ignore-left", value_name = "NAME")]
    ignored_left: Vec<String>,
    /// 不比较指定的新表列，可重复
    #[arg(long = "ignore-right", value_name = "NAME")]
    ignored_right: Vec<String>,
}

impl From<ColumnArgs> for ColumnRules {
    fn from(args: ColumnArgs) -> Self {
        // Clap requires exactly two values per occurrence. Preserve commas
        // and equals signs as part of a name, including in repeated mappings.
        let (pairs, remainder) = args.mappings.as_chunks::<2>();
        debug_assert!(remainder.is_empty());
        Self {
            mappings: pairs
                .iter()
                .map(|[left, right]| ColumnPair {
                    left: left.clone(),
                    right: right.clone(),
                })
                .collect(),
            ignored_left: args.ignored_left,
            ignored_right: args.ignored_right,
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

#[derive(Serialize)]
struct Output<'a> {
    #[serde(flatten)]
    summary: &'a Summary,
    #[serde(skip_serializing_if = "Option::is_none")]
    column_scope: Option<&'a ColumnScope>,
}

fn print_summary(data: &Comparison, json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    let s = &data.summary;
    if json {
        serde_json::to_writer(
            &mut out,
            &Output {
                summary: s,
                column_scope: data.column_scope.as_ref(),
            },
        )?;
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
        if let Some(scope) = &data.column_scope {
            let renamed = scope.pairs.iter().filter(|p| p.left != p.right).count();
            writeln!(
                out,
                "比较 {} 列    改名匹配 {renamed} 列    忽略原表 {} 列、新表 {} 列",
                scope.pairs.len(),
                scope.ignored_left.len(),
                scope.ignored_right.len()
            )?;
        }
    }
    Ok(())
}

fn run(mut options: Options, rules: ColumnRules, params: Params) -> Result<ExitCode> {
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
    let data = compare_with_rules(&options, &rules, &cancel, progress)?;
    let kind = params.kind.map(Kind::from);
    // Reject an oversized HTML audit header before publishing either export.
    if params.csv.is_some() && params.html.is_some() && data.column_scope.is_some() {
        report::validate_html_header(&data, kind)?;
    }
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
    print_summary(&data, params.json)?;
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
            encoding,
            rows,
        } => {
            let sample = preview(&delimiter.input(file, encoding), rows as usize)?;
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
            left_encoding,
            right_encoding,
            columns,
            params,
        } => run(
            Options::new(
                left_delimiter.input(before, left_encoding),
                right_delimiter.input(after, right_encoding),
                keys,
            ),
            columns.into(),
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
                ColumnRules::default(),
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
