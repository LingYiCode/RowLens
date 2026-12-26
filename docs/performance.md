# 大表对账实测与复现

在一台 Core i5-11400H 电脑上，Windows 版行鉴用 **167.897 秒**完成 7,600 万条输入记录的对账，观测到的进程峰值工作集为 **44.8 MiB**。这组数据在归并时需要二十多 GB 临时空间。运行前请先为临时文件选好磁盘。

## 17.50 GB，22 列，5 列组合键

[一个真实的 CSV 对账需求](https://github.com/aswinkarthik/csvdiff/issues/65)提到，用户在 Windows 11 上比较两张 22 列大表时遇到内存分配失败。我们按该问题的文件规模、行数和键位置[生成了合成数据](../examples/generate_large.rs)。原始业务数据和机器配置未知，无法据此比较两个工具的速度。

| 输入 | 数据行数 | 文件长度（含表头） | 顺序 |
| --- | ---: | ---: | --- |
| before.csv | 35,000,000 | 8,000,000,150 字节 | 键升序 |
| after.csv | 41,000,000 | 9,500,000,150 字节 | 键降序 |

组合键按 `store`、`day`、`region`、`batch`、`slot` 的顺序匹配，对应从 0 开始的第 0、6、1、13、18 列。每 100 条原表记录中有一条金额修改，新表另有 600 万条新增。预期汇总如下。

```json
{"left_rows":35000000,"right_rows":41000000,"added":6000000,"removed":0,"changed":350000,"conflicts":0,"unchanged":34650000}
```

测量范围从启动命令行程序到退出，包含解析、排序、归并、生成差异索引和清理。各次均使用默认 48 MiB 排序预算，只输出 JSON 汇总。生成样本、绘制界面和导出明细另计。

- **Windows 10 x64，19045。** 使用 [59947b2](https://github.com/LingYiCode/RowLens/commit/59947b2) 对应的 Windows 发布包。原生进程运行一次，汇总符合预期，退出后临时目录为空。PowerShell 用秒表计时，每 150 毫秒读取进程的 `PeakWorkingSet64`，观测最大值为 46,968,832 字节。
- **Ubuntu 26.04，WSL2，DrvFS。** 在同一台电脑上从 Linux 访问 Windows 磁盘。旧版两次遇到内存分配错误，第二次定位到归并临时文件的 128 KiB 读取。[修复后](https://github.com/LingYiCode/RowLens/commit/8d228ac)再次运行，7 次同类读取返回 `ENOMEM`，全部恢复。汇总与 Windows 一致，退出码为 0，临时目录已清空。GNU time 记录耗时 **675.32 秒**，峰值 RSS **45,124 KiB**。本次启用了 `strace` 跟踪文件读写，计时包含跟踪开销，不能直接与原生运行比较速度。

两个环境都使用 NTFS 压缩目录存放输入，临时目录未压缩。样本含大量重复填充字符，文件的逻辑长度可能明显大于实际占用。工作集、Linux 峰值驻留内存和排序预算口径不同，均不能代表操作系统缓存或桌面程序的全部内存需求。

## 临时磁盘与内存

- 引擎分段排序后归并，另存差异及分页索引。每 10 秒抽样统计临时目录中的文件长度总和，Windows 全程最高样本为 21.15 GB，WSL2 归并阶段最高样本为 22.94 GB。短时峰值可能更高。
- 复现这组大表时，建议先为临时文件留出 **30 GB**。若还要在同一磁盘生成两份输入，建议开始时至少有 **50 GB** 可用，另计编译、导出和其他程序需要的空间。长键、短行、大量重复键或差异会改变占用，请按自己的样本试跑。
- 在桌面设置中选择临时文件位置，或用 `--temp-dir` 指定已存在且仅供可信用户访问的目录。正常退出或取消会清理索引，生成的输入和成功导出的文件由使用者保留。
- `--memory-mib` 控制排序缓冲。减小预算会增加分段和归并次数。单条 CSV 逻辑记录上限为 4 MiB，字段数上限为 16,384。本文文件大小按十进制 GB 计算，内存按 1 MiB = 1,048,576 字节计算。

## 复现步骤

在仓库根目录运行，使用 Rust stable 和锁定依赖。以下命令采用 Cargo 默认输出目录。建议先用 **1** 个单位验证，实际生成 35,000 和 41,000 行。确认空间充足后，换一个空目录并把单位数改成 **1000**，即可生成完整样本。生成器拒绝覆盖已有文件。

```sh
cargo build --release --locked --no-default-features --bin rowlens --example generate_large
mkdir -p bench/scratch
./target/release/examples/generate_large bench/inputs 1
/usr/bin/time -v ./target/release/rowlens compare bench/inputs/before.csv bench/inputs/after.csv \
  -k store -k day -k region -k batch -k slot --temp-dir bench/scratch --json
```

Linux 使用 GNU time 的实际耗时和最大驻留集（KiB）。若要复现 WSL2 诊断，在上面命令的 `-v` 与 `./target/release/rowlens` 之间插入以下参数。跟踪日志可能包含本机文件路径，请勿公开上传。

```sh
strace -f -y -qq -e trace=read,readv,write,writev,openat,pread64,pwrite64,lseek,fsync,fdatasync,close,statx -e status=failed -o bench/syscalls.log
```

当单次读写明确返回 `OutOfMemory` 时，行鉴最多再试三次。128 KiB 的请求会依次缩小到 64、16、4 KiB，已经成功读写的字节不会重放。若仍然失败，建议将临时目录换到 Linux 本地文件系统后重试。

Windows PowerShell 可用同一条 Cargo 构建命令，然后在仓库根目录生成样本并计时。

```powershell
New-Item -ItemType Directory -Path bench/scratch -Force | Out-Null
.\target\release\examples\generate_large.exe bench/inputs 1
$process = [Diagnostics.Process]::new()
$process.StartInfo.FileName = (Resolve-Path .\target\release\rowlens.exe).Path
$process.StartInfo.Arguments = 'compare bench/inputs/before.csv bench/inputs/after.csv -k store -k day -k region -k batch -k slot --temp-dir bench/scratch --json'
$process.StartInfo.UseShellExecute = $false
$peak = 0L
$timer = [Diagnostics.Stopwatch]::StartNew()
[void]$process.Start()
while (-not $process.WaitForExit(150)) {
    $process.Refresh()
    if ($process.HasExited) { break }
    $peak = [Math]::Max($peak, $process.PeakWorkingSet64)
}
$timer.Stop()
if ($process.ExitCode -ne 0) { throw "RowLens exit $($process.ExitCode)" }
$timer.Elapsed.TotalSeconds
$peak
$process.Dispose()
```

小样本应得到 6,000 条新增、350 条修改、34,650 条相同，删除和待确认均为 0。短于一次轮询的运行可能采不到工作集。使用发布包复测时，保留同一组输入并将可执行文件路径改为解压后的 `rowlens.exe`。

## 1.76 GB 乱序与异常记录

另一组样本使用 22 列、2 列组合键，包含 UTF-8 BOM、引号内换行、列序变化、重复键、空键和字段数错误。两张表共 7,035,000 行、1,760,183,781 字节。在同一台机器的 WSL2 ext4 文件系统上连续运行三次，输入、输出和临时目录均在 Linux 文件系统中。未手动清空系统缓存。

| 次数 | 实际耗时 | 峰值 RSS |
| ---: | ---: | ---: |
| 1 | 12.59 秒 | 45,320 KiB |
| 2 | 15.34 秒 | 45,352 KiB |
| 3 | 11.93 秒 | 45,312 KiB |

```sh
mkdir -p mixed/scratch
python3 crates/reconcile/tools/generate.py mixed/inputs --rows 3500000 --width 22 --shuffle --reorder --conflicts
/usr/bin/time -v ./target/release/rowlens compare mixed/inputs/left.csv mixed/inputs/right.csv \
  -k order_id -k line_no --temp-dir mixed/scratch --json
```

三次汇总均与生成器的 `expected.json` 一致。新增、删除、修改各 35,000 条，待确认 245,000 条源记录，相同 3,325,000 条。另一次单独导出核对了 CSV 全部 350,000 条差异和 HTML 的 5,000 条预览。处理中发送中断信号也验证了退出码 130，未留下半成品或临时索引。
