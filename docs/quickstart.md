# 行鉴 RowLens 使用说明

解压整个压缩包后启动桌面程序。行鉴直接在本机读写数据，无需启动服务或安装 Node.js。

| 系统 | 启动桌面端 | 运行命令行示例 |
| --- | --- | --- |
| Windows x64 | 双击 `rowlens-desktop.exe` | PowerShell 运行 `.\rowlens.exe demo --json` |
| Linux x64 | 运行 `./rowlens-desktop` | `./rowlens demo --json` |
| macOS Apple Silicon | 打开 `RowLens.app` | `./rowlens demo --json` |

## 第一次使用

1. 点击 **载入示例**，确认已勾选 **订单号** 和 **明细编号**，点击 **开始对账**。
2. 查看 6 条修改、3 条新增、2 条删除和 3 条待确认源记录。原表 A 在左，新表 B 在右。
3. 在「全部差异」按 `Ctrl+F`，输入 `SO-240112`。连续按三次回车定位新表源记录 `#10`，此时显示 `3 / 3`。按 `Shift+Enter` 回到上一条，按 `Esc` 关闭查找。macOS 用 `⌘` 替代 `Ctrl`。
4. 按 `Ctrl+G` 输入 `1`，按回车回到第一条记录。按 `Ctrl+Shift+F` 输入「单价」，按 `Ctrl+Enter` 查看 `168.00` 到 `158.00` 的变化。按 `Esc` 返回筛选框，用 `↑ ↓` 逐条核对。按回车返回列表并保留筛选，按 `Esc` 关闭字段筛选。
5. 选择 **导出结果**。保存全部差异时，若已筛选分类，请取消勾选 **仅导出当前分类** 并选择 CSV。请用新文件名保存。
6. 点击 **新建**，拖入自己的两份带表头的 CSV 或 TSV。核对样本后，按 `Ctrl+F` 搜索列名，回车切换勾选。按 `F6` 切到匹配顺序，用 `Shift+↑/↓` 调整组合键。

## 读取格式

文字乱码、所有值挤在一列或提示无法解码时，点击对应文件名下的编码和分隔符。也可以按 `F7` 调整 A 原表，按 `F8` 调整 B 新表。macOS 可从「文件」菜单进入。按 `Tab` 移动焦点、回车选中，选择「重新预览」后核对文字和列数。

默认按 UTF-8 读取，另可选 GBK / GB18030、Big5、UTF-16LE、UTF-16BE。请按来源系统选择，若有 BOM 须与所选编码匹配。GB18030 与 Big5 使用 WHATWG 规则，部分字符与旧版 GB18030 或 Windows CP950 不同。自动识别只针对逗号、制表符、分号和竖线。

预览只取前 8 条样本。全量对账遇到坏字符时会回到相应文件，提示来源记录号和原文件字节位置。两者均从 1 开始，表头是第 1 条，字节位置包含 BOM。取消或试读失败会保留上次成功的预览与匹配设置。

## 列名或列数不同

按 `Ctrl+Shift+M` 打开「对比范围」。同名列自动对应，顺序可以不同。将「金额」配对到「实付」，或排除只在一边出现的「更新时间」。每份表内的列名须唯一，保留列须一一对应。匹配键不能排除。选错时按 `Ctrl+Z` 撤销。

应用后再开始对账。即使没有差异，也可查看自定义范围。更换来源文件或修改格式导致表头变化时，须重新设置匹配键和范围。表头未变时，修改格式会保留设置，请核对新样本。

命令行也可按侧选择编码和配对列。以下示例假设左侧是 GBK，右侧是 UTF-16LE，除指定列外其余列同名。Windows 使用 `.\rowlens.exe`。

```sh
./rowlens inspect old.csv --encoding gbk --rows 3
./rowlens compare old.csv new.tsv -k 订单号 --left-encoding gbk --right-encoding utf-16le --map 金额 实付 --ignore-left 更新时间 --json
```

## 核对长字段

点击有变化的字段查看「首处不同」。位置从 1 开始按 Unicode 码点计数。一个表情可能由多个码点组成，回车 CR 和换行 LF 各占一位。空格显示为「空格」和 `U+0020`，一侧提前结束时显示「字段结束」。只定位首处变化，后文仍可能有其他差异。桌面端最多预览前 4,000 位，可滚动查看。点击「复制原值」可获取该字段的完整内容。

## 离线报告

HTML 最多收录 5,000 条差异，内嵌数据上限为 16 MiB。按 `/` 全文搜索收录的记录，按回车切换命中项。按 `Ctrl+Shift+F` 可筛选字段名，全文搜索仍包含隐藏列。窄屏下点一条记录打开详情。点击有变化的字段名定位差异，长值先预览 160 位，点「展开全文」查看完整内容。旧版报告需要重新导出才能使用新功能。

## 外观与动效

按 `Ctrl+,` 选择跟随系统、浅色或深色。可独立勾选「减少动态效果」，再点「恢复跟随系统」取消手动设置。中文和表情依赖本机字体。Linux 可安装 Noto Sans CJK 和 Noto Color Emoji。

桌面端只保存外观和动效偏好。临时目录、排序预算、源文件路径和业务数据均不会写入偏好文件。

| 系统 | 偏好文件 |
| --- | --- |
| Windows | `%LOCALAPPDATA%\RowLens\preferences.json` |
| macOS | `~/Library/Application Support/RowLens/preferences.json` |
| Linux | `$XDG_CONFIG_HOME/RowLens/preferences.json`，默认 `~/.config/RowLens/preferences.json` |

如果配置文件损坏或无法安全写入，新的设置仅本次有效。以 `--demo` 或 `--smoke-test` 启动不会读写偏好文件。离线报告在浏览器中单独保存外观选择。浏览器禁用本地存储时仍可切换，重新打开时恢复跟随系统。

## 大文件

在右上角的设置里选择空间充足的临时目录。分块压缩可减少重复文本的临时占用，差异记录与索引仍需磁盘空间。请分别预留输入、临时数据和导出空间。排序缓冲默认为 48 MiB，解析、索引和界面另占内存。处理期间按 `Esc` 可取消，正常退出时会清理临时索引。请勿同时编辑原始文件。

单条逻辑记录按 UTF-8 计最多 4 MiB，最多 16,384 列。遇到重复键、空键或字段数异常，请先检查「待确认」里的来源和记录号。即使排除列，仍会按各自的完整表头检查字段数。导出结果可包含排除项名称和异常记录的多余字段，请勿把排除列当作脱敏手段。

## 来源与授权

[图文指南](https://github.com/LingYiCode/RowLens/blob/main/docs/design.md) · [源码与下载](https://github.com/LingYiCode/RowLens) · [反馈问题](https://github.com/LingYiCode/RowLens/issues/new/choose)

本软件使用 Apache License 2.0。请保留随包的 `LICENSE`、`NOTICE`、`LICENSE-Lucide` 和 `THIRD-PARTY-NOTICES.txt`。
