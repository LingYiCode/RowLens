//! Batch client. Machine-readable output goes to stdout, progress to stderr.
mod interrupt;
mod progress;

use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum};
use reconcile::{
    ColumnPair, ColumnRules, ColumnScope, Comparison, Encoding, Input, InputSide, Kind, Options,
    RuleSet, StorageMonitor, Summary, compare_with_profile, compare_with_rules, preview,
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
        after_help = "示例  rowlens compare before.csv after.csv -k 订单号 -k 明细编号 --csv diff.csv\n规则  rowlens compare before.csv after.csv --rules monthly.rowlens.json --json\n改名  rowlens compare old.csv new.csv -k 订单号 --map 订单号 单号 --ignore-left 旧批次 --json\n未指定的列按同名匹配。忽略同名列时，两侧各指定一次。异常记录的额外字段仍会保留。"
    )]
    Compare {
        /// 原表
        before: PathBuf,
        /// 新表
        after: PathBuf,
        /// 原表中用于匹配的列名。多列键重复传入 -k
        #[arg(short, long = "key", required_unless_present = "rules")]
        keys: Vec<String>,
        /// 读取本地对账规则，不与手工主键、列对应、编码或分隔符选项混用
        #[arg(long, value_name = "FILE", conflicts_with_all = [
            "keys", "left_delimiter", "right_delimiter", "left_encoding",
            "right_encoding", "mappings", "ignored_left", "ignored_right"
        ])]
        rules: Option<PathBuf>,
        #[command(flatten)]
        settings: Settings,
        #[command(flatten)]
        params: Params,
    },
    /// 保存或检查不含文件路径与数据记录的本地规则
    Rules {
        #[command(subcommand)]
        action: RuleCommand,
    },
    /// 用内置的两份订单样例运行对账
    Demo {
        #[command(flatten)]
        params: Params,
    },
}

#[derive(Subcommand)]
enum RuleCommand {
    /// 只读两侧表头，验证并保存主键、列对应、忽略项和读取格式
    Save {
        /// 原表
        before: PathBuf,
        /// 新表
        after: PathBuf,
        /// 原表主键，按所需顺序重复传入 -k
        #[arg(short, long = "key", required = true)]
        keys: Vec<String>,
        #[command(flatten)]
        settings: Settings,
        /// 新建 UTF-8 JSON 文件，不覆盖已有文件
        #[arg(long, value_name = "FILE")]
        out: PathBuf,
    },
    /// 只核对规则与两侧表头，不检查数据记录
    Check {
        /// 原表
        before: PathBuf,
        /// 新表
        after: PathBuf,
        #[arg(long, value_name = "FILE")]
        rules: PathBuf,
    },
}

#[derive(Args)]
struct Settings {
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
}

impl Settings {
    fn inputs(self, before: PathBuf, after: PathBuf) -> (Input, Input, ColumnRules) {
        (
            self.left_delimiter.input(before, self.left_encoding),
            self.right_delimiter.input(after, self.right_encoding),
            self.columns.into(),
        )
    }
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
    /// 在标准错误中分行报告阶段进度和临时文件逻辑大小，可与 --json 一起使用
    #[arg(long)]
    progress: bool,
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

enum Selection {
    Manual(ColumnRules),
    Saved(RuleSet),
}

fn run(mut options: Options, selection: Selection, params: Params) -> Result<ExitCode> {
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
    let cancel = &interrupt::CANCELLED;
    let monitor = params.progress.then(StorageMonitor::default);
    let mut log =
        progress::Reporter::new(monitor.as_ref(), io::stderr().is_terminal() && !params.json);
    let progress = |p| log.update(p, None);
    let data = match (selection, &monitor) {
        (Selection::Manual(rules), Some(m)) => {
            m.compare_with_rules(&options, &rules, cancel, progress)
        }
        (Selection::Saved(profile), Some(m)) => {
            m.compare_with_profile(&options, &profile, cancel, progress)
        }
        (Selection::Manual(rules), None) => compare_with_rules(&options, &rules, cancel, progress),
        (Selection::Saved(profile), None) => {
            compare_with_profile(&options, &profile, cancel, progress)
        }
    }?;
    let kind = params.kind.map(Kind::from);
    // Reject an oversized HTML audit header before publishing either export.
    if params.csv.is_some() && params.html.is_some() && data.column_scope.is_some() {
        report::validate_html_header(&data, kind)?;
    }
    if let Some(output) = params.csv {
        data.export_csv(&output, kind, true, cancel, |p| log.update(p, None))
            .with_context(|| format!("写入 CSV 失败，目标为 {}", output.display()))?;
    }
    if let Some(output) = params.html {
        let matches = data.summary.count(kind);
        report::export_html(&data, &output, kind, cancel, |p| {
            log.update(p, Some(matches))
        })
        .with_context(|| format!("写入 HTML 失败，目标为 {}", output.display()))?;
    }
    print_summary(&data, params.json)?;
    log.finish();
    Ok(
        if params.fail_on_diff && data.summary.total_differences() > 0 {
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        },
    )
}

// Preserve original strings for matching and machine-readable output.
// Human-facing diagnostics must remain one line even for quoted CSV headers.
fn terminal_text(input: &str) -> String {
    let mut text = String::new();
    for ch in input.chars() {
        if ch.is_control()
            || matches!(ch, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        {
            text.extend(ch.escape_default());
        } else {
            text.push(ch);
        }
    }
    text
}

fn rule_command(action: RuleCommand) -> Result<ExitCode> {
    let (profile, status) = match action {
        RuleCommand::Save {
            before,
            after,
            keys,
            settings,
            out,
        } => {
            let (left, right, columns) = settings.inputs(before, after);
            let profile = RuleSet::from_files(&left, &right, &keys, &columns)?;
            profile
                .save_with_cancel(&out, &interrupt::CANCELLED)
                .context("保存规则文件失败")?;
            (profile, "规则已保存")
        }
        RuleCommand::Check {
            before,
            after,
            rules,
        } => {
            let profile = RuleSet::load(&rules).context("读取规则文件失败")?;
            profile.check_files(before, after)?;
            (profile, "规则与表头匹配")
        }
    };
    let mut out = io::stdout().lock();
    writeln!(out, "{status}。仅核对表头和规则，未检查数据记录。")?;
    writeln!(
        out,
        "原表 {} 列    新表 {} 列    主键 {} 列",
        profile.headers(InputSide::Left).len(),
        profile.headers(InputSide::Right).len(),
        profile.keys().len()
    )?;
    for (index, key) in profile.keys().iter().take(8).enumerate() {
        let short: String = key.chars().take(80).collect();
        let more = if short.len() < key.len() { "…" } else { "" };
        writeln!(out, "  {}. {}{more}", index + 1, terminal_text(&short))?;
    }
    if profile.keys().len() > 8 {
        writeln!(out, "  另有 {} 个主键列", profile.keys().len() - 8)?;
    }
    if profile.same_headers() {
        writeln!(out, "两侧列名相同，请核对 A 是原表、B 是新表。")?;
    }
    Ok(ExitCode::SUCCESS)
}

fn execute(command: Command) -> Result<ExitCode> {
    // Install before even the demo directory is created. Read-only commands
    // have no scratch or output files and retain their usual signal behavior.
    if matches!(command, Command::Compare { .. } | Command::Demo { .. })
        || cfg!(unix)
            && matches!(
                command,
                Command::Rules {
                    action: RuleCommand::Save { .. }
                }
            )
    {
        interrupt::install().context("无法监听中断信号")?;
    }
    match command {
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
            rules,
            settings,
            params,
        } => {
            if let Some(path) = rules {
                let profile = RuleSet::load(&path).context("读取规则文件失败")?;
                let (left, right) = profile.inputs(before, after);
                let options = Options::new(left, right, profile.keys().to_vec());
                run(options, Selection::Saved(profile), params)
            } else {
                let (left, right, columns) = settings.inputs(before, after);
                run(
                    Options::new(left, right, keys),
                    Selection::Manual(columns),
                    params,
                )
            }
        }
        Command::Rules { action } => rule_command(action),
        Command::Demo { params } => {
            let example = sample::create()?;
            run(
                Options::new(
                    Input::new(example.path().join(sample::BEFORE)),
                    Input::new(example.path().join(sample::AFTER)),
                    sample::KEYS.map(String::from).to_vec(),
                ),
                Selection::Manual(ColumnRules::default()),
                params,
            )
        }
    }
}

fn storage_hint(command: &Command) -> &'static str {
    match command {
        Command::Rules {
            action: RuleCommand::Save { .. },
        } => "规则保存位置的磁盘空间或配额不足。请释放空间，或将规则保存到其他磁盘。",
        _ => {
            "磁盘空间或配额不足。请释放空间，或用 --temp-dir 指定其他磁盘上的临时目录，并检查导出位置。"
        }
    }
}

fn main() -> ExitCode {
    let command = Client::parse().command;
    let storage_hint = storage_hint(&command);
    match execute(command) {
        Ok(code) => code,
        Err(err) => {
            let message = terminal_text(&format!("{err:#}"));
            if reconcile::storage_full(err.as_ref()) {
                let _ = writeln!(io::stderr(), "行鉴：{storage_hint}\n{message}");
            } else {
                let _ = writeln!(io::stderr(), "行鉴：{message}");
            }
            match err.downcast_ref::<reconcile::Error>() {
                Some(reconcile::Error::Cancelled) => interrupt::status(),
                _ => ExitCode::from(2),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_full_hint_for_rules_targets_the_save_location() {
        let hint = |args: &[&str]| storage_hint(&Client::try_parse_from(args).unwrap().command);
        let save = hint(&[
            "rowlens", "rules", "save", "a", "b", "-k", "id", "--out", "r.json",
        ]);
        assert!(save.contains("规则保存位置"));
        assert!(!save.contains("--temp-dir"));
        assert!(
            hint(&["rowlens", "compare", "a", "b", "--rules", "r.json"]).contains("--temp-dir")
        );
    }
}
