# 大表对账实测与复现

在同一台 Windows 电脑上比较两份合计 **17.50 GB、7,600 万条记录**的合成订单，候选引擎用时中位数 **57.23 秒**，临时文件峰值采样中位数 **1.95 GB**，峰值工作集中位数 **44.86 MiB**。这组样本包含大量重复文本，且两个输入各自有序。难压缩、乱序或差异很多时，收益会小得多。

## 17.50 GB，22 列，5 列组合键

[一位 Windows 用户](https://github.com/aswinkarthik/csvdiff/issues/65)比较两张大表时遭遇内存分配失败。我们按该需求的文件长度、行数和键位置[生成合成数据](../examples/generate_large.rs)。原始数据与设备未知，以下只比较行鉴的不同版本。

| 输入 | 数据行数 | 文件长度（含表头） | 键顺序 |
| --- | ---: | ---: | --- |
| before.csv | 35,000,000 | 8,000,000,150 字节 | 升序 |
| after.csv | 41,000,000 | 9,500,000,150 字节 | 降序 |

组合键按 `store`、`day`、`region`、`batch`、`slot` 顺序匹配，对应零基列号 0、6、1、13、18。每 100 条原表记录中修改一条金额，新表另有 600 万条新增。每轮均核对以下汇总、退出码 0、输入修改时间不变和临时目录清空。

```json
{"left_rows":35000000,"right_rows":41000000,"added":6000000,"removed":0,"changed":350000,"conflicts":0,"unchanged":34650000}
```

### Windows 原生交错对照

Windows 10 x64 19045，Core i5-11400H，系统可见内存 15.85 GiB。输入在 NTFS 压缩目录，临时目录在同一卷且未压缩。用同一份输入交替执行公开版和候选版各三次，未主动清空系统缓存。使用默认 48 MiB 排序预算，只输出 JSON。计时从启动 CLI 到退出，含解析、排序、归并、结果索引与清理，生成样本、桌面绘制及导出另计。

| Windows x64 MSVC 构建 | 三轮实际耗时（秒） | 耗时中位数 | 进程 CPU 时间中位数 | 峰值工作集中位数 | 临时峰值采样中位数 |
| --- | --- | ---: | ---: | ---: | ---: |
| [v0.2.0 · 2a70ebe](https://github.com/LingYiCode/RowLens/commit/2a70ebe) | 158.810、119.991、122.756 | 122.756 秒 | 68.594 秒 | 44.82 MiB | 23.079 GB |
| [候选 · 0b14afe](https://github.com/LingYiCode/RowLens/commit/0b14afe5cc414057388c5172a836c2a41fd0a954) | 57.232、59.737、53.911 | 57.232 秒 | 47.891 秒 | 44.86 MiB | 1.946 GB |

本例耗时中位数减少 53.4%，临时峰值采样中位数减少 91.6%。PowerShell 每等待 150 毫秒读取一次 `PeakWorkingSet64`，并累计当时仍存在的临时文件逻辑长度。三次目录峰值分别为 23.082、23.079、23.070 GB 和 1.946、1.946、1.940 GB。短时峰值可能漏采。工作集不包含系统的全部文件缓存，文件长度也可能与磁盘实际分配量不同。GB 用十进制，MiB 和 GiB 用二进制。

<details>
<summary>构建与归档校验</summary>

两次 CI 都使用 `windows-2025`、`x86_64-pc-windows-msvc`、Rust 1.101.0 和 `cargo +stable build --locked --release --bins`。两个 CLI 均显示 `0.2.0`，请用提交和 SHA-256 区分。以下 ZIP 指可分发的 `RowLens-v0.2.0-windows-x64.zip`，实验 CI 另有外层下载容器。

| 文件 | SHA-256 |
| --- | --- |
| [公开版 ZIP](https://github.com/LingYiCode/RowLens/actions/runs/51993975247/job/160758452450) | `fc496551b5e9caeb798724c11a0bafbc22ff0c621307c2ee386132f13ff342e8` |
| 公开版 `rowlens.exe` | `ec78e2150a5ae432e0315eabdbd4e2be4464b6c54e4dd26afe142d1c39a76d06` |
| [候选 ZIP](https://github.com/LingYiCode/RowLens/actions/runs/51995634677/job/160763719508) | `4bd81718e32bea84407ef26d3e54caa5e5f322facf09b51e4937b176625134c8` |
| 候选 `rowlens.exe` | `6a12d91477961a8555d325f77078fbacc48ac377421c95f1c1178c5355da474d` |

</details>

### 跨环境复核

在同一台电脑、同一份 NTFS 输入上另测了[引擎提交 66fd3b3](https://github.com/LingYiCode/RowLens/commit/66fd3b3) 的两个纯 CLI 构建，各运行一次。构建目标、系统调用和采样方式不同，请分别解读。

| 平台和 Rust 目标 | 实际耗时 | 峰值内存 | 临时目录最高采样 |
| --- | ---: | ---: | ---: |
| Windows 原生，Linux 交叉编译 `x86_64-pc-windows-gnu` | 55.353 秒 | 工作集 45.65 MiB | 1.924 GB |
| Ubuntu 26.04.1 WSL2，`x86_64-unknown-linux-gnu` | 202.288 秒 | RSS 45,340 KiB | 1.946 GB |

WSL2 可见内存 7.68 GiB，内核 6.18.58.1，通过 DrvFS 访问 NTFS 输入和临时目录。Python 用 `wait4` 读取峰值 RSS，每等待 750 毫秒统计一次临时文件长度，共 170 个有效样本，未启用 `strace`。

## 为什么占用会变

- 旧版这组数据的排序文件共约 21.154 GB，包含行值、组合键、来源和长度信息。另有约 1.953 GB 的差异及索引。输入、临时数据和导出文件需要分别留空间。
- 候选版在分段的首、中、尾抽样。可压缩时使用最多 64 KiB 的 LZ4 块，节省不足约 12.5% 的块原样保存。高熵段可直接顺序读写。两条路径均校验完整性，对账仍逐值精确比较。
- 已排序区间完全分开时可直接顺读，减少中间归并。分段耗尽并通过校验后，先关句柄再删除该临时文件。差异与分页索引保持可随机读取，直到结果关闭。全量变化或重复键很多时，结果本身可能占满大半空间。
- `--memory-mib` 控制排序缓冲，另需解析、当前记录和 I/O 缓冲。单条 CSV 逻辑记录上限为 4 MiB，字段数上限为 16,384。减小排序预算可能增加归并次数。

### 同样 200 MB 输入，需要多少临时空间

[9c6d2e2](https://github.com/LingYiCode/RowLens/commit/9c6d2e270e8bbe37405fe2b602972edda1b8ae2d) 可用 `--progress` 在标准错误中查看阶段和空间，`--json` 仍只把汇总写到标准输出。以下每次读入 2,000,000 条数据，共 200,000,028 字节，不另导出 CSV 或 HTML。每侧 100 万行，行长固定为 100 字节。相同组用同一输入读两遍，全变组修改每行的 80 字节值。最后两项只调换组合键顺序。

| 原表与新表 | 键序 | 修改条数 | 临时峰值（字节） | 相对输入 |
| --- | --- | ---: | ---: | ---: |
| 重复字符，值相同 | id、line | 0 | 28,148,498 | 0.14 倍 |
| 重复字符，值全变 | id、line | 1,000,000 | 252,391,514 | 1.26 倍 |
| 随机 Base64，值相同 | id、line | 0 | 191,751,701 | 0.96 倍 |
| 随机 Base64，值全变 | id、line | 1,000,000 | 292,289,797 | 1.46 倍 |
| 随机 Base64，值全变 | line、id | 1,000,000 | 440,338,457 | 2.20 倍 |

同样大小的输入，临时峰值相差约 **15.6 倍**。重复内容容易压缩。全量变化需要保存两侧值和索引。交换键序后，许多排序分段要一直保留到归并后段。请按实际值分布、键序及差异量试跑，表中倍数不构成上限。

- 计量覆盖排序分段、结果与索引。逐次累加缓冲和压缩层之后成功写入的字节，成功删段时扣除，不扫描目录。这个逻辑长度不含内存缓冲、文件系统元数据或独立导出文件。磁盘分配、压缩和配额会影响实际可用空间。
- 工作盘余量为后台查询的近期读数。探测失败、过期或尚无读数时省略。对账结束后不继续采样。不要将余量当作已预留的容量。
- 读取进度按原文件字节计算。归并统计各轮累计访问的记录数，可能超过两表总行数。导出按已编码的条数计算，HTML 达到行数或字节限制时说明实际收录量。达到阶段总量后仍可能在写盘，待出现「对账完成」再核对退出码。

<details>
<summary>复现输入与计量开销</summary>

[Python 生成器](../crates/reconcile/tools/generate_storage.py) 采用标准库，默认每份 1 万行，目标目录必须为空或不存在。以下完整实验生成四份约 100 MB 的文件。键与顺序见表，前两组使用 `steady`，后三组使用 `noise`。相同组把 `-a.csv` 文件同时作为原表和新表。

```bash
python3 crates/reconcile/tools/generate_storage.py measurements --rows 1000000
mkdir measurements/scratch
cargo build --locked --release --no-default-features --bin rowlens
target/release/rowlens compare measurements/noise-a.csv measurements/noise-b.csv \
  -k line -k id --memory-mib 48 --temp-dir measurements/scratch --json --progress
```

比较三种配置，表中始终按 **旧版 / 新版默认 / 新版加 `--progress`** 排列。旧版取 [b6bb74c](https://github.com/LingYiCode/RowLens/commit/b6bb74c6642a82bf127db912e4726ca179df7754)，新版取 9c6d2e2。两个提交分别使用独立的 Cargo 构建目录。机器为 i5-11400H、WSL2 ext4、Rust 1.101.0、Python 3.14.4。CLI 限定到同一逻辑 CPU，排序预算 48 MiB，不清空系统文件缓存。

两批各先为每种组合预热一次，再按三种配置的六个排列各运行一轮。每格为 12 个有效样本的中位数。墙钟从启动至退出，CPU 秒数为进程用户态和内核态之和，CPU 与峰值 RSS 由 Linux `wait4` 返回。每轮校验 JSON、退出码和临时目录。所有计量组的临时峰值均与上表一致。

| 输入 | 墙钟（秒） | CPU（秒） | 峰值 RSS（MiB） |
| --- | ---: | ---: | ---: |
| 重复字符，相同 | 0.780 / 0.830 / 0.878 | 0.779 / 0.830 / 0.877 | 46.20 / 46.37 / 46.35 |
| 重复字符，全变 | 1.031 / 0.971 / 1.039 | 1.030 / 0.970 / 1.035 | 46.25 / 46.26 / 46.32 |
| 随机值，相同 | 1.138 / 1.141 / 1.190 | 1.137 / 1.140 / 1.189 | 46.20 / 46.37 / 46.38 |
| 随机值，全变 | 1.410 / 1.466 / 1.381 | 1.408 / 1.455 / 1.374 | 46.24 / 46.37 / 46.38 |
| 随机值，全变、换键序 | 2.151 / 2.432 / 2.351 | 2.150 / 2.428 / 2.344 | 46.08 / 46.26 / 46.26 |

两批均遇到其他编译任务。复测 90 次计时中，50 次在启停检查时观察到后台编译，均保留。换键序的旧版墙钟在 1.32–2.67 秒间波动，新版默认中位数比旧版高 13.1%。分组比较新版自身，启用进度后墙钟中位数变动从 −5.8% 到 +7.0%，峰值 RSS 中位数变化在 0.1 MiB 内。无法从这些时间差单独推断监视开销。

</details>

### 中断与清理

CLI 收到可处理的中断后会协作取消，清理本次临时文件，保留输入和已完整发布的导出。Linux 上在读原表、读新表、合并排序段、对齐、写 CSV 和写 HTML 六个阶段分别发送重复信号，均无残留或成功提示。Unix 上 `SIGINT`、`SIGTERM`、`SIGHUP` 的取消退出码分别为 130、143、129，继承的忽略设置仍生效。不可捕获的强制终止或断电不保证清理。磁盘或配额不足时，请核对工作盘和导出盘余量，释放空间或更换目录后重试。

### 本地快盘的反例

同机 WSL2 ext4，输入和临时目录都在 Linux 文件系统中。比较与 v0.2.0 同一引擎的旧版和 66fd3b3 的 Linux release CLI，各四轮，逐轮对调先后顺序，表中为实际耗时和临时峰值采样的中位数。目录每等待约 4 毫秒扫描一次。短任务会受缓存和后台负载影响。

| 合成输入 | 旧版 → 候选耗时 | 旧版 → 候选临时空间 |
| --- | ---: | ---: |
| 326.89 MB，中文、列序变化、重复键、空键和错列 | 1.346 → 1.581 秒 | 398.5 → 50.4 MB |
| 316.80 MB，随机 Base64，乱序且全部变化 | 1.468 → 1.648 秒 | 692.7 → 694.7 MB |
| 同样的随机输入，仅 55 条变化 | 1.176 → 1.151 秒 | 350.9 → 350.9 MB |

中文样本以额外 CPU 时间换取了临时空间。随机样本走原样存储，两版的排序文件均为 350.90 MB，几 MB 的峰值差异受采样时刻影响。两端还单独逐字节核对了同一报告模板下的完整差异 CSV 和离线 HTML，结果一致。

## 后续实验 · 乱序表排序

单独比较 [0b14afe](https://github.com/LingYiCode/RowLens/commit/0b14afe5cc414057388c5172a836c2a41fd0a954) 和 [新排序实现](https://github.com/LingYiCode/RowLens/commit/f0bbf13f3b292808aec5d076d3c1c490bde38368)。分段压缩、校验和归并方式相同。新实现仍用 12 字节保存一条排序索引，其中 8 字节缓存键里可能有差异的部分。抽样只决定缓存位置，缓存相同时比较完整排序标签，包含来源和记录号。正序或逆序的分段跳过缓存步骤。

同机 WSL2 ext4，Rust 1.101.0，Linux x86-64 release，排序预算 48 MiB。每组做 12 轮，逐轮交换运行顺序。CLI 绑定同一个逻辑 CPU，未清文件缓存。若启动或退出时观察到后台编译，则将对应的正反两轮一起重测。仍有其他系统负载。表中为进程 CPU 用时中位数，含用户态和内核态。配对变化取各轮「新值 ÷ 基线 − 1」的中位数。

| 合成输入 | 基线 → 新排序 CPU 秒 | 配对变化 | 用时减少的轮数 |
| --- | ---: | ---: | ---: |
| 326.89 MB · 中文、乱序、重复键与异常记录 | 1.250 → 1.115 | -12.3% | 11/12 |
| 316.80 MB · 随机内容，全量变化 | 1.020 → 0.833 | -16.8% | 12/12 |
| 316.80 MB · 同样的乱序键，仅 55 条变化 | 0.896 → 0.708 | -18.5% | 12/12 |
| 2.80 GB · 22 列，5 列组合键，原表正序、新表逆序 | 7.291 → 7.280 | -4.2% | 8/12 |

有序五键表两侧 CPU 中位数相近，不能据此推断稳定提速。表中四组的峰值 RSS 中位数差均不超过 16 KiB，七组样本另行核对了完整差异 CSV 和有上限的 HTML 报告，均逐字节一致。

另测 300.02 MB 的变长文本键表，首轮 6 对 CPU 配对变化为 +4.9%，追加到 18 对后为 **+1.7%**（0.801 → 0.825 秒，仅 7 对用时减少）。多个键共享相同缓存字节时，仍需比较完整标签。

<details>
<summary>变长文本键样本的生成规则</summary>

两表均为 UTF-8、LF、表头 `id,note`，每侧 550,000 行。令 `i` 从 0 开始，原表取 `k = i × 104729 % 550000`，新表取 `k = i × 7919 % 550000`。键由 `["单","A","📦","交易区"][k % 4]`、`k % 24` 个零、连字符和补齐六位的 `k` 组成。第二列为 `N`、`华东发货` 和 235 个小写 `x`，新表 `k % 100 == 0` 时首字母改为 `Y`。按 `id` 对账应有 5,500 条修改。

</details>

复测时为两份源码设置不同的 `CARGO_TARGET_DIR`，各运行 `cargo build --locked --release --no-default-features --bin rowlens`。使用下方 Linux 步骤生成同一组输入，五键样本将生成器单位改为 160。在两版 CLI 前加 `taskset -c 4 /usr/bin/time -f '%U %S %M'`，按本机情况选择可用的逻辑 CPU，前两项之和为近似 CPU 秒。实验使用 `wait4` 读取子进程计时，另一逻辑 CPU 每约 4 毫秒检查临时目录，逐轮核对分类计数与退出清理。

## 五种输入编码与百万行中文订单

比较 [21da92e](https://github.com/LingYiCode/RowLens/commit/21da92ef8f464dbebc62a1e318d7bc96edbd1d89) 和 [b1bcc9a](https://github.com/LingYiCode/RowLens/commit/b1bcc9a8573274974429660f63ed42a69475281e) 两个开发提交。每组订单各生成一份 UTF-8 和一份混合编码输入，解码后的文字、键、列序和换行完全相同。原表、新表均有 9 列，新表列序反转。未指定列对应、排除项或分隔符。

| 样本 | 提交 | 原表 / 新表 | 输入合计 MB | 实际秒数 | 峰值 RSS MiB | 临时峰值 MB |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| 有序 | 21da92e | UTF-8 / UTF-8 | 198.85 | 0.944 | 46.05 | 63.04 |
| 有序 | b1bcc9a | UTF-8 / UTF-8 | 198.85 | 0.979 | 46.13 | 63.04 |
| 有序 | b1bcc9a | UTF-16LE / UTF-16BE | 251.98 | 0.984 | 46.29 | 63.04 |
| 乱序 | 21da92e | UTF-8 / UTF-8 | 198.94 | 1.561 | 46.06 | 62.55 |
| 乱序 | b1bcc9a | UTF-8 / UTF-8 | 198.94 | 1.585 | 46.21 | 62.55 |
| 乱序 | b1bcc9a | GB18030 / Big5 | 162.49 | 1.621 | 46.37 | 62.55 |

有序组按「訂單號、明細」对账，共 200 万条，修改 1,000 条。乱序组把「明細」放在键首，双方独立乱序，共 200.1 万条，新增、删除各 1,000 条，修改 15,000 条，重复键、空键、错列共涉及 7,000 条待确认记录。两组的 JSON 汇总、全量差异 CSV 和离线 HTML 分别与基线逐字节一致，运行结束后临时目录均为空。

同机 Core i5-11400H、WSL2 ext4、Rust 1.101.0，Linux x86-64 release CLI，排序预算 48 MiB。每个组合预热一次，每组的三种配置按六种先后顺序各测一轮。耗时、峰值 RSS 和临时峰值取中位数。计时从启动到退出，含写出三种结果。用 `wait4` 读取进程峰值 RSS，每约 20 毫秒统计临时文件逻辑长度，可能漏掉瞬时峰值。未清系统文件缓存。

第一轮遇到后台编译，乱序基线波动在 1.60–3.18 秒之间。表内采用全组复测，CLI 绑定逻辑 CPU 4，各次启停检查均未发现编译进程。按轮配对计算，新版默认 UTF-8 耗时变化的中位数为有序 **+2.8%**、乱序 **+2.2%**。不同编码的文件长度和文字分布会影响用时，以上结果仅对这些合成样本成立。

<details>
<summary>复现编码样本</summary>

使用独立构建目录和同一报告模板。生成器默认每侧 1,000 条基础记录，目标目录必须为空或不存在。下面的完整数据约占 812 MB，另需临时目录和导出空间。

```sh
cargo build --locked --release --no-default-features --bin rowlens
mkdir -p bench/scratch
python3 crates/reconcile/tools/generate_encodings.py bench/ordered --thousands 1000
python3 crates/reconcile/tools/generate_encodings.py bench/shuffle --thousands 1000 --shuffle
./target/release/rowlens compare bench/ordered/left.utf-16le.csv bench/ordered/right.utf-16be.csv \
  -k 訂單號 -k 明細 --left-encoding utf-16le --right-encoding utf-16be --temp-dir bench/scratch \
  --json --csv bench/ordered.csv --html bench/ordered.html
./target/release/rowlens compare bench/shuffle/left.gb18030.csv bench/shuffle/right.big5.csv \
  -k 明細 -k 訂單號 --left-encoding gb18030 --right-encoding big5 --temp-dir bench/scratch \
  --json --csv bench/shuffle.csv --html bench/shuffle.html
```

在两个提交上对照默认路径时，改用各目录中的 `left.csv` 和 `right.csv`，去掉 `--left-encoding` 和 `--right-encoding`，为每轮导出指定新文件名。核对 `expected.json` 和输出文件摘要。

</details>

## 复现步骤

在仓库根目录使用锁定依赖。先用 1 个单位验证，应得到 6,000 条新增、350 条修改、34,650 条相同。完整实验改用新目录和 1000 个单位。生成器拒绝覆盖已有文件。若复测旧版，建议为临时目录预留 **30 GB**，连同两份输入至少留 **50 GB**，另计编译和导出。其他业务数据可先用小样本估算。`--temp-dir` 请指向已有的专用目录。正常取消会清理临时文件，强制终止或断电可能留下残余。

### Windows PowerShell

使用 NTFS 卷，先创建空的输入目录并启用压缩，临时目录保持未压缩。[测量脚本](../crates/reconcile/tools/measure_windows.ps1)会校验样本长度、分类统计、退出码和临时目录清理情况。短任务可能没有采到内存或磁盘数据，此时对应值为 null。

```powershell
cargo +stable build --locked --release --bins --example generate_large
New-Item -ItemType Directory -Path bench/inputs,bench/scratch | Out-Null
compact.exe /C /Q bench\inputs
$units = 1
.\target\release\examples\generate_large.exe bench/inputs $units
.\crates\reconcile\tools\measure_windows.ps1 -Binary .\target\release\rowlens.exe -Inputs bench/inputs -Scratch bench/scratch -Units $units
```

复测已构建的两版程序时，在各自的目录中用 `Get-FileHash -Algorithm SHA256` 核对归档与 CLI，保留同一组输入，交替更换 `-Binary` 三轮。

### Linux CLI

```sh
cargo build --release --locked --no-default-features --bin rowlens --example generate_large
mkdir -p bench/scratch
./target/release/examples/generate_large bench/inputs 1
/usr/bin/time -v ./target/release/rowlens compare bench/inputs/before.csv bench/inputs/after.csv \
  -k store -k day -k region -k batch -k slot --temp-dir bench/scratch --json
```

WSL2 跨文件系统复核时，将输入和临时路径换到前述 NTFS 卷并复用同一份文件。Windows GNU 交叉构建使用 MinGW-w64，并在 Cargo 命令中加入 `--target x86_64-pc-windows-gnu`。

以下命令生成并验证上表三组快盘样本，需要 Python 3.9 或更高版本。将 JSON 汇总与对应目录下的 `expected.json` 比较。

```sh
python3 crates/reconcile/tools/generate.py bench/mixed --rows 650000 --width 22 --shuffle --reorder --conflicts
python3 crates/reconcile/tools/generate_noise.py bench/random
python3 crates/reconcile/tools/generate_noise.py bench/sparse --sparse
./target/release/rowlens compare bench/mixed/left.csv bench/mixed/right.csv \
  -k order_id -k line_no --temp-dir bench/scratch --json
for sample in random sparse; do
  ./target/release/rowlens compare "bench/$sample/before.csv" "bench/$sample/after.csv" \
    -k id --temp-dir bench/scratch --json
done
```

## 历史测量与故障诊断

[v0.1.0](https://github.com/LingYiCode/RowLens/commit/59947b2) 的 Windows 原生单次耗时为 167.897 秒，峰值工作集 46,968,832 字节。旧版 WSL2 两次遇到分配失败，第二次定位到归并临时文件的 128 KiB 读取。[修复后](https://github.com/LingYiCode/RowLens/commit/8d228ac)七次同类 `ENOMEM` 均恢复，峰值 RSS 45,124 KiB，临时目录每 10 秒抽样最高 22.94 GB。该次 675.32 秒包含 `strace` 跟踪开销。

可在 GNU time 的 `-v` 和 CLI 程序路径之间插入以下参数。跟踪日志可能包含本机路径，请勿公开上传。

```sh
strace -f -y -qq -e trace=read,readv,write,writev,openat,pread64,pwrite64,lseek,fsync,fdatasync,close,statx -e status=failed -o bench/syscalls.log
```

单次读写明确返回 `OutOfMemory` 时，行鉴最多再试三次。128 KiB 的请求会依次缩小到 64、16、4 KiB，已经成功读写的字节不会重放。若仍然失败，建议改用 Linux 本地临时目录。

### 历史样本 · 1.76 GB 乱序与异常记录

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
