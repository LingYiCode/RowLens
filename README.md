# 行鉴 RowLens

[![三端构建与测试](https://github.com/LingYiCode/RowLens/actions/workflows/ci.yml/badge.svg)](https://github.com/LingYiCode/RowLens/actions/workflows/ci.yml)
[![Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-116c5b)](LICENSE)

两份 CSV 的行序变了，「金额」也改名为「实付」，哪些订单真的改了金额？把原表和新表拖进行鉴，配对这两列，再按订单号和明细编号对齐记录。预览、对账和导出都在本机完成。

![行鉴桌面版审阅订单字段变化](docs/images/review.png)

[下载行鉴](https://github.com/LingYiCode/RowLens/releases/latest) · [图文操作指南](docs/design.md) · [大表性能实测](docs/performance.md) · [构建与发布](docs/automation.md) · [提交问题](https://github.com/LingYiCode/RowLens/issues/new/choose)

## 开始使用

**Windows x64 用户**可从 [Releases](https://github.com/LingYiCode/RowLens/releases/latest) 下载文件名以 `-setup-x64.exe` 结尾的安装程序，按[中文向导](docs/design.md#在-windows-上安装)安装到当前账户，从开始菜单打开「行鉴 RowLens」。安装和对账均无需管理员权限。也可选择 ZIP 便携版，完整解压后直接运行。

首次打开时，按[六步引导](docs/design.md#第一次核对示例)在实际界面核对一笔订单。原表不变。按 `Esc` 跳过，随时从 **帮助 → 操作引导** 重看。已有表格或结果时，练习结束会回到原来的工作区。

| 平台 | 桌面程序 | 命令行 |
| --- | --- | --- |
| Windows x64 | 安装版从开始菜单打开，ZIP 版双击 `rowlens-desktop.exe` | `rowlens.exe` |
| Linux x64 | 解压 tar.gz 后运行 `./rowlens-desktop` | `rowlens` |
| macOS Apple Silicon | 解压 tar.gz 后打开 `RowLens.app` | `rowlens` |

Windows 版未做代码签名，macOS 版采用临时签名，未经 Apple 公证。系统可能提示安全警告或阻止打开。下载后请按 [构建与发布说明](docs/automation.md) 校验 SHA-256。Linux 版基于 Ubuntu 24.04 构建，桌面端需要图形会话、可用的图形驱动和中文字体。表情和生僻字依赖本机字体，缺字时仍可核对差异位置的 Unicode 编码。

1. 点击 **载入示例**，或拖入两份带表头的文件。A 是原表，B 是新表。若文字或分列异常，点击文件名下的编码和分隔符，分别调整[读取格式](docs/design.md#读取格式)。
2. 同名列会自动配对，列序可以不同。若两侧表头有出入，按 `Ctrl+Shift+M` 打开[对比范围](docs/design.md#确认对比范围)，配对改名列或排除无需核对的列。
3. 勾选能唯一确定一行的一列或多列。按 `Ctrl+F` 搜索列名，按 `F6` 切换到 **匹配顺序**，用 `Shift+↑/↓` 调整顺序。确认后点击 **开始对账**。
4. 通过 **修改、新增、删除、待确认** 筛选记录。选中左侧条目，右侧显示来源记录号和字段差异。勾选 **只看变化** 可隐藏相同字段。
5. 选择 **导出结果**。若已筛选分类，默认仅导出当前分类。要保留全部差异，请取消勾选 **仅导出当前分类** 并选择 CSV。HTML 适合离线检索和审阅。

**查找订单。** 在差异列表中按 `Ctrl+F` 精确查找当前分类内的匹配键。组合键可只输入第一列，也可以从第一列起按键顺序粘贴多列，用制表符分隔。按 `Enter` 定位，继续按 `Enter` 或 `Shift+Enter` 切换命中。按 `Ctrl+G` 可跳到当前分类的第 N 条记录。

**核对同一列。** 按 `Ctrl+Shift+F` 输入部分字段名，用 `↑ ↓` 逐条核对。按回车返回列表并保留筛选，按 `Esc` 关闭字段筛选。离线 HTML 也支持按字段名筛选。按 `/` 可全文搜索报告内的主键、字段值和记录号，范围包含隐藏列。

**定位长字段。** 点击变更字段，或在筛选框只剩一个变更列时按 `Ctrl+Enter`。两端都会显示[第一处不同](docs/design.md#定位长字段)的位置和前后文。末尾空格、制表符、换行和字段结束分别标记。桌面端可复制完整原值，离线报告中可展开全文。

**大表对账。** 开始前可点选键页底部的 **工作盘**，查看可用空间或换到其他磁盘。对账期间可查看[当前阶段、临时文件大小和峰值](docs/design.md#工作盘与对账进度)。按 `Esc` 取消，等清理完成再重试。工作盘设置仅在当前会话有效。

**外观与快捷键。** 按 `Ctrl+,` 调整外观与动效。桌面端默认跟随系统，[本机偏好文件](docs/quickstart.md#外观与动效)只记录外观、动效和是否已看过引导。报告可单独切换浅色和深色。用 `Ctrl+Enter` 开始对账、`1–5` 筛选、`↑ ↓` 切换记录、`Ctrl+E` 导出。macOS 用 `⌘` 替代 `Ctrl`。

## 复用对账规则

如果每月核对同一类报表，选好匹配键后按 `Ctrl+Shift+S`，另存为 `monthly.rowlens.json`。下次在新建页按 `Ctrl+Shift+L` 或单独拖入规则，再选择两份新表。已选好表时，行鉴会直接按规则试读。

点击 **查看明细** 核对键序、配对和排除项，确认 A/B 方向后再应用。列序可以变，新增、缺失、改名或重复的列需要[先复核](docs/design.md#复用对账规则)。规则保留两侧完整列名、读取格式和匹配设置，不保存文件路径或数据行。分享前请检查表头有无敏感信息。

## 命令行

在解压目录或安装目录运行。Windows 默认安装目录为 `%LOCALAPPDATA%\Programs\RowLens`，PowerShell 中将 `./rowlens` 写成 `.\rowlens.exe`。

```sh
./rowlens demo --progress --json --csv diff.csv --html review.html
./rowlens inspect old.csv --rows 3 --encoding gb18030
./rowlens compare before.csv after.csv -k 订单号 -k 明细编号 --csv result.csv
./rowlens compare old.csv new.tsv -k 订单号 --left-encoding gbk --right-encoding utf-16le --map 订单号 单号 --map 金额 实付 --ignore-left 更新时间 --ignore-right 批次 --json
./rowlens compare A.csv B.tsv -k id --kind changed --html changes.html --fail-on-diff
```

各条命令独立运行。`-k` 按顺序填写原表列名。`--map 原列 新列`、`--ignore-left 原列`、`--ignore-right 新列` 均可重复。两侧同名列要同时排除时，请左右各指定一次。显式指定范围后，`--json` 汇总增加 `column_scope`，列出配对、排除项和匹配键顺序。

`demo` 和 `compare` 可加 `--progress`，进度写入标准错误，可与 `--json` 合用。成功返回 0，启用 `--fail-on-diff` 且发现差异时返回 1，参数或数据错误返回 2。用 `Ctrl+C` 中断通常返回 130，Unix 下处理 `SIGTERM` 返回 143、处理 `SIGHUP` 返回 129。内置示例包含 13 条相同、6 条修改、3 条新增、2 条删除和 3 条待确认源记录。

### 保存、检查和使用规则

假设两侧列名相同，按订单号和明细编号核对。将三个命令依次运行，后两步可以换成下一期的文件。

```sh
./rowlens rules save before.csv after.csv -k 订单号 -k 明细编号 --out monthly.rowlens.json
./rowlens rules check before.csv after.csv --rules monthly.rowlens.json
./rowlens compare before.csv after.csv --rules monthly.rowlens.json --json
```

`rules save` 也接受手动编码、分隔符、配对与排除参数。保存和检查只核对表头与规则，可能预读少量数据，不验证数据行。正式对账重新核对表头后逐行处理。`--rules` 不能与手动匹配键、列设置或读取格式混用。规则文件采用 JSON v1，最大 16 MiB，保存时不会覆盖已有文件。

## 对账与资源限制

在 [17.50 GB、7,600 万条合成订单对照实验](docs/performance.md)中，Windows x64 命令行从 v0.2.0 到[新存储实现 0b14afe](https://github.com/LingYiCode/RowLens/commit/0b14afe5cc414057388c5172a836c2a41fd0a954)，三轮耗时中位数从 122.76 秒降至 57.23 秒，临时文件峰值采样中位数从 23.08 GB 降至 1.95 GB。两份样本各自有序，含大量重复文本。乱序、难压缩或差异多的文件可能需要更多时间和空间。

- 两侧分别选择 UTF-8（默认）、GBK / GB18030、Big5、UTF-16LE 或 UTF-16BE。若有 BOM，须与所选编码一致。自动识别只针对逗号、制表符、分号和竖线。支持带引号的换行，单条逻辑记录按 UTF-8 计最多 4 MiB，最多 16,384 列。
- 每份文件内列名须唯一。保留列要一一对应，匹配键不可排除。按解码后的文本比较，保留前导零、空格和金额精度。两份文件可以使用不同编码。
- 重复键、空键、字段数异常及受影响的另一侧记录进入“待确认”，按源记录计数。记录号从表头 1 开始，忽略物理空行。字段数仍按原表头校验，排除列不能修复短行或多出字段的记录。
- Rust 引擎分块排序并按内容选择压缩，归并时释放已读完的分段。默认排序缓冲为 48 MiB，另有解析、索引和界面开销。请分别为临时文件和导出文件留足磁盘空间。可用 `--memory-mib 32 --temp-dir /path/to/fast-disk` 调整，临时目录应已存在且仅供可信用户访问。
- CSV 使用 UTF-8 BOM。为降低表格软件执行公式的风险，部分字段会加单引号前缀，`-20.00` 和原本带单引号的 `'-20.00` 可能导出成相同文本。精确核对请保留原文件，或查看桌面端的字段原值。
- HTML 包含全量汇总和所选范围前 5,000 条以内的差异，内嵌数据上限 16 MiB。排除列的名称可在范围中复核，异常记录仍可能包含额外字段。分享前请检查敏感信息。
- 保留原文件，拒绝覆盖已有导出文件。一次请求 CSV 和 HTML 时依次保存，后者失败时已完成的 CSV 仍会保留。正常退出时清理临时索引。

## 从源码运行

安装 Rust stable、Git 和本机开发工具。Windows 使用 MSVC 与 Windows SDK，macOS 使用 Xcode。Ubuntu 24.04 可安装以下依赖。

```sh
sudo apt-get update
sudo apt-get install build-essential pkg-config libfontconfig-dev libwayland-dev \
  libxkbcommon-dev libxcb1-dev libxkbcommon-x11-dev libvulkan1 mesa-vulkan-drivers \
  fonts-noto-cjk xdg-desktop-portal xdg-desktop-portal-gtk
```

```sh
git clone https://github.com/LingYiCode/RowLens.git
cd RowLens
cargo run --locked --bin rowlens-desktop -- --demo
cargo run --release --locked --no-default-features --bin rowlens -- demo --json
cargo build --release --locked --bins
```

桌面端使用 GPUI，命令行和桌面端共用 `crates/reconcile`。TypeScript 报告模板已随源码提交。修改 `web/` 时使用 Node.js 24，执行 `npm ci`、`npm run build` 并提交更新后的 `assets/report/index.html`。修改 `assets/desktop/rowlens.svg` 后，在构建报告前先运行 `node web/icons.mjs`，用本机 Chrome 重新生成 Windows、macOS 和 Linux 图标。

## 测试与贡献

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --bins
python3 .github/scripts/verify_native.py
npm ci
npm run check
npm test
npm run test:browser
```

跨平台验收脚本需要 Python 3.10 以上和图形会话，Windows 使用 `python`。浏览器测试需要 Chrome，可用 `CHROME` 指定 Chromium 路径。请用虚构数据[报告问题](https://github.com/LingYiCode/RowLens/issues/new/choose)，敏感问题请参阅[安全指引](.github/SECURITY.md)。

## 许可

采用 [Apache License 2.0](LICENSE)。第三方声明见 [NOTICE](NOTICE) 和 [Lucide 许可](assets/desktop/LICENSE-Lucide)。下载包内的 `THIRD-PARTY-NOTICES.txt` 列出该平台的 Rust 依赖、来源和随附的许可文本。
