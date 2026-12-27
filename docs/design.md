# 从导入到复核

点击「载入示例」后，可以用同一组订单试选匹配键、查找记录、导出报告。长备注与 500 列宽表的截图另用合成数据演示。macOS 请用 `⌘` 替代文中的 `Ctrl`。

## 在 Windows 上安装

从[发布页](https://github.com/LingYiCode/RowLens/releases/latest)下载以 `-setup-x64.exe` 结尾的安装程序，[核对校验值](automation.md#发布与校验)后双击。向导仅为当前账户安装，不需要管理员权限。

第二步可保留默认位置 `%LOCALAPPDATA%\Programs\RowLens`，或选择你在本机固定磁盘上拥有且可以写入的文件夹。下图使用示例路径。开始菜单会自动添加「行鉴 RowLens」，桌面快捷方式可选。

![安装选项页，选择专用文件夹和是否创建桌面快捷方式](images/windows-setup.png)

确认安装位置后点「安装」。等待安装结束，保留「打开行鉴」并点「完成」。已有偏好的用户可从「帮助」重看引导。使用 ZIP 便携版时，完整解压后双击 `rowlens-desktop.exe`。

## 第一次核对示例

首次使用直接进入导入页。点击高亮按钮或按回车，使用内置订单练习。原表不变。按 `Esc`、点击「跳过」或直接拖入自己的文件，都可以离开引导。

![在实际导入页点亮载入示例按钮](images/guide-start.png)

1. 点「载入示例」，依次勾选「订单号」「明细编号」。同一订单有多件商品，要用这两列共同确定一条记录。
2. 点「开始对账」，选「修改」看到 6 条记录。点第一条的「单价」，核对 `168.00` 变为 `158.00`。点「完成引导」后可继续浏览，不会自动导出。

![第六步在实际差异中核对原表和新表的单价](images/guide-price.png)

按 `F1` 或打开「帮助」，选择「操作引导」重看。有已选文件或结果时，会在同一窗口单独练习。完成、跳过或按 `Ctrl+W` 可返回原来的记录、筛选条件和焦点。`Ctrl+Q` 退出整个应用。普通「载入示例」仍会预选两列。

## 选表

左侧 A 是原表，右侧 B 是新表。字母与紫、绿两色从导入一直沿用到字段对照。可以同时选择两份文件，也可以分开拖入。方向选反时，在预览页点击中间的交换按钮。

![导入原表和新表](images/import.png)

## 读取格式

点击文件名下的编码和分隔符，分别调整 A 原表与 B 新表。也可以用 `Tab` 和回车操作，或按 `F7`、`F8` 分别打开两侧设置。macOS 可从「文件」菜单进入。弹窗内用 `← →` 切换编码和分隔符，`↑ ↓` 选择，`Ctrl+Enter` 重新预览。

下图的 A 来自 GB18030 制表符文件，B 来自 Big5 竖线文件。两份文件最初都按 UTF-8 读取失败。修正 A 后会自动显示 B。橙色提示注明上一次失败时使用的编码。选择 Big5 后点击「重新预览」，检查繁体字、数字和列数。自动识别只用于分隔符，编码请按来源选择。

![B 新表首次按 UTF-8 读取失败，切换到 Big5 后可以重新预览](images/read-format.png)

UTF-16 文件须选择正确的字节序，若有 BOM 则须与选择一致。GBK / GB18030 和 Big5 遵循 [WHATWG 编码标准](https://encoding.spec.whatwg.org/#big5)，部分字符可能与旧版 GB18030 或 Windows CP950 有出入。

前 8 条样本正常也可能在全量对账时遇到坏字符。此时行鉴会打开出错一侧的读取格式，显示记录号和原文件字节位置。表头为记录 #1，字节从 1 开始并包含 BOM。取消或试读失败时，保留上次成功的预览和设置。重试成功且表头一致时保留键序和配对。若已自定义对比范围，请按「复核范围」检查配对。表头改变或更换文件后需重新设置。

## 确认对比范围

列名相同会自动配对，列顺序可以不同。遇到改名或多余的列，按 `Ctrl+Shift+M` 打开「对比范围」。先核对分隔符，再处理未配对列。每列只能配对一次，同名列也可以拆开重配。

请将[原表示例](../tests/fixtures/column_scope_before.csv)和[新表示例](../tests/fixtures/column_scope_after.csv)的原始文件分别下载为 `A.csv` 和 `B.csv`。为保留前导零，避免用电子表格软件重新保存。

1. 勾选「订单号」「行号」作组合键。打开对比范围，将它们依次配对到「单号」「明细」，再将「金额」配到「实付」。
2. 原表排除「更新时间」「历史标签」，新表排除「批次」。确认还保留 4 对字段，点击「应用范围」。样本取自各表第一条数据，两条样本可能属于不同订单。
3. 开始对账。应有 1 条修改、1 条删除、1 条新增和 5 条待确认。原表来源记录 #8（表头记为 #1）缺少末列，即使该列已排除，行鉴也会报告列数异常。

![在两份合成订单中配对四对字段，保留组合键顺序](images/column-scope.png)

`Ctrl+F` 搜索两侧列名，`F6` 切换输入框和列表。列表内按 `↑ ↓` 选列，回车执行配对、拆开或恢复，`Delete` 排除，`Ctrl+Z` 撤销。匹配键要先取消勾选才能排除。交换原表和新表会反转配对并保留键序，编码和分隔符随文件一起交换。

## 确认匹配键

预览并排显示已配对的列，两边的样本仍按各自文件顺序排列。按 `Ctrl+F` 搜索列名，按回车切换勾选。右侧「匹配顺序」始终保留已选列。按 `F6` 切到该面板，使用 `Shift+↑/↓` 调整组合键顺序，或用 `Delete` 移除。

示例使用「订单号」和「明细编号」共同确定一条记录。若底部提示重复或空键，点击提示可定位相应样本。样本检查仅覆盖预览记录，点击「开始对账」才会核对全表。

![按原表和新表的样本选列，在右侧调整匹配顺序](images/setup.png)

## 工作盘与对账进度

开始对账前点「工作盘」，或在偏好设置里更换临时文件夹。行鉴会在后台试用临时目录，检查所在文件系统向当前进程报告的可用量。读数只供参考，**不会预留空间**。虚拟磁盘或稀疏文件可能先受宿主物理磁盘限制。工作盘仅本次有效，恢复「自动选择」可撤销指定。

Windows 的默认临时目录不可用时，「自动选择」会尝试当前账户的本地应用数据目录。没有操作原文件或另存结果的权限时，请选择你有权读取的文件和可写的保存位置。

![分阶段核对合成订单，显示临时文件大小、峰值和工作盘可用空间](images/progress.png)

- **进度**　先整理原表与新表，再核对记录。百分比只代表当前阶段。多轮归并可能重复访问记录。显示「收尾」时仍在处理，完成以结果页为准。很快结束的任务会直接显示结果。
- **空间**　临时大小和峰值按本次对账保留的分段、差异文件与索引的逻辑长度统计，不含另存的导出。实际占用受文件系统影响。运行中的可用量取最近读数，读取失败或过期时显示「未知」。
- **取消与重试**　按 `Esc` 请求取消，等清理结束再操作。关闭正在对账、导出或保存规则的窗口会先询问。工作盘空间不足时可换目录，保留两份表和匹配设置，重新开始对账。保存结果或规则时空间不足则另选保存位置，已成功写出的完整文件仍保留。

命令行的 `compare` 和 `demo` 支持 `--progress --json`。标准错误逐段记录输入字节、两侧行数、归并访问次数、临时文件大小与峰值，以及可读到的工作盘空间。导出时还会报告已处理条数和 HTML 截断情况。标准输出保留 JSON。

## 复用对账规则

下个月收到同一来源的表格，可以沿用本月的键序、配对和排除项。以下操作使用上面的[两份订单样表](#确认对比范围)。

1. 完成配对后，在选键页确认「订单号」排第 1、「行号」排第 2。若已进入结果页，点击「调整对账」。按 `Ctrl+Shift+S` 打开「保存规则」，另存为 `monthly.rowlens.json`。文件已存在时换一个名称。
2. 新建对账，单独拖入这份规则。先看「查看明细」，按 `Ctrl+1` 核对完整键序，`Ctrl+2` 看配对，`Ctrl+3` 检查排除项。此处只显示规则中的列名。可按 `Ctrl+F` 搜索，`Esc` 清空搜索或返回规则。
3. 在 A、B 两侧分别选择 `A.csv` 和 `B.csv`。如果已经选好表格，按 `Ctrl+Shift+L` 打开规则即可直接试读，普通 `.json` 规则也请从这里打开。

![按月度规则试读，先看完整键序和排除项，再确认两份文件及前导零](images/rules.png)

两侧首条订单分别为 `001` 和 `006`，行序不同不影响按键对账。若选反，点击「交换文件」。两边表头相同时尤其需要检查方向。点击「应用规则」，核对 4 对字段与样本，再开始对账，仍应看到 8 条差异。

### 表头改变后怎么办

将 `B.csv` 复制为 `B-April.csv`，用文本编辑器只把表头的「实付」改为「收款」。将这份副本放在 B 侧，载入同一规则，窗口会指出缺少和新增的列名。

![新表少了实付、多了收款，点击 B 的更换可以只重选这一侧](images/rule-mismatch.png)

- **选错文件**　点击 B 的「更换」，选择原来的 `B.csv`。两侧表头匹配后再应用。
- **本期表头确实调整了**　取消载入。用本期文件重新核对读取格式，在「对比范围」里把「金额」配到「收款」，检查排除项和匹配键，再另存新规则。取消和试读失败都保留原先的设置。

列的顺序允许变化，列名按解码后的原文逐一匹配，空格、大小写和前导零都有意义。重名列、增减列和改名都会阻止应用。开始对账时还会复核实际文件的表头，无法凭此确认其数据行与上次相同。请勿在对账过程中修改输入文件。

### 规则里保存了什么

规则文件是 UTF-8 JSON，格式版本为 1，含转义与排版在内最多 16 MiB。只在你主动保存时写入。它保留两侧完整列名（含已排除列）、编码、分隔符设置、配对、排除项和匹配键顺序。选择「自动识别」时，下次会重新判断分隔符。源文件路径、数据行、排序预算和临时目录不会写入。**列名本身可能含有敏感信息**，请在分享前检查。

使用同一对样表，在命令行也能完成上述操作。请先确认目标规则文件不存在。Windows PowerShell 把 `./rowlens` 换成 `.\rowlens.exe`。

```sh
./rowlens rules save A.csv B.csv -k 订单号 -k 行号 --map 订单号 单号 --map 行号 明细 --map 金额 实付 --ignore-left 更新时间 --ignore-left 历史标签 --ignore-right 批次 --out monthly.rowlens.json
./rowlens rules check A.csv B.csv --rules monthly.rowlens.json
./rowlens compare A.csv B.csv --rules monthly.rowlens.json --json
```

`rules check` 只核对表头和规则，读取缓冲区可能预读部分数据。重复键、行宽错误或后续记录中的坏字符要等正式对账才能完整检查。使用 `--rules` 时，请省略手工匹配键、配对、排除、编码和分隔符参数。

## 审阅差异

左侧列出差异，右侧对照当前记录的各个字段。摘要展示第一处变化，并注明其余变更列数。待确认的记录保留来源和逻辑记录号，即使键相同也能辨别。勾选「只看变化」可隐藏相同字段。

![对账差异和两侧字段](images/review.png)

### 查找重复订单

在「全部差异」中按 `Ctrl+F`，输入 `SO-240112` 并按回车。用 `Enter` 或 `Shift+Enter` 在三个命中项之间循环。第 3 条命中是新表源记录 `#10`，在完整列表中排第 6。切到「待确认」再返回「全部差异」，选中的仍是新表这条记录。

![查找重复订单，右侧显示新表源记录 10](images/find.png)

按 `Esc` 关闭查找。要跳到当前分类的指定序号，按 `Ctrl+G`。点击「调整对账」返回选列，点击「新建」清空工作区。

### 连续核对同一列

在右侧底部点击「筛选字段」或按 `Ctrl+Shift+F`，输入「单价」。按 `↑ ↓` 切换订单，按回车把焦点移回列表并保留筛选。若同时开启「只看变化」，单价未变的记录不会显示这一列。按 `Esc` 退出字段筛选，回到刚才查看的字段附近。

### 定位长字段

点击字段，或在字段名筛选框只剩一列时按 `Ctrl+Enter`。下图的两条配送备注看起来一样，原表却在第 2,442 位多了一个空格。弹窗列出差异附近的片段、字符名称和 `U+0020` 编码。新表在此之前就已经结束。按 `Esc` 回到刚才的筛选框。

![深色窗口中定位配送备注结尾的空格，另一侧显示字段结束](images/difference.png)

位置从 1 开始，按 Unicode 码点计数。一个表情可能包含多个码点。组合符、回车 CR、换行 LF 各占一位。周围片段里的控制符以 `·` 提示，复制时保留原值。此处仅定位首处变化，之后仍可能有其他差异。桌面端最多预览 4,000 位，滚动可查看预览，点击「复制原值」可获取完整字段。

## 导出后复核

自定义范围的对账结果和 HTML 报告会保留「对比范围」入口，窄屏上显示「列范围」。即使零差异，也可以核对配对、匹配键顺序和已排除的列名。筛选字段可输入任一侧列名。排除列不会导出该列的值，异常记录仍可能带有额外字段，分享前请检查内容。

若已筛选分类，导出前可取消勾选「仅导出当前分类」。保留完整差异请选择 CSV。离线 HTML 最多内嵌 5,000 条差异、16 MiB 数据。按 `/` 可全文检索报告内的主键、字段值和记录号。多个词用空格分隔，记录需同时包含这些词。按回车查找下一条，按 `Shift+Enter` 回到上一条，按 `Esc` 清空搜索。

![在浏览器中离线复核导出的差异](images/report.png)

报告的[深色外观](images/report-dark.png)沿用桌面端的线条图标。CSV 为降低执行公式的风险，可能让 `-20.00` 和原本带单引号的 `'-20.00` 导出成相同文本。请保留源文件，精确复核时查看桌面端或报告已收录的原值。

有变化的字段名带有下划线和箭头，点击可查看首处不同。只筛到一个变更列时也可按 `Ctrl+Enter` 打开。超过 160 位的字段可以「展开全文」。按 `Esc` 返回当前字段，再次按下可结束字段筛选。旧报告的界面随文件保存，要使用新版界面请重新导出。

下图在 500 列的订单中搜索「杭州」，再按 `Ctrl+Shift+F` 输入「结算金额 450」。右侧只显示这一列，左侧全文搜索仍包含隐藏的城市列。清除字段筛选后，报告会回到包含第 450 列的字段页。手机上点一条记录展开[窄屏详情](images/fields-mobile.png)，用上方箭头切换记录。

![在全文搜索命中项里逐条核对第 450 列](images/fields.png)

## 外观与动效

桌面右上角打开「偏好设置」或按 `Ctrl+,`，可切换跟随系统、浅色和深色。只想取消动画时，勾选「减少动态效果」即可。「恢复跟随系统」让动效再次采用系统设置。[本地偏好文件](quickstart.md#外观与动效)只记住外观、动效和是否已看过引导。

![在偏好设置中使用深色和减少动态效果](images/preferences.png)

报告右上角可单独切换外观。浏览器拒绝本地存储时，手动选择仅本次有效。中文、表情符号和数字字宽依赖设备字体。Linux 可安装 Noto Sans CJK 和 Noto Color Emoji。缺字时，可通过 `U+` 编码核对差异。

## 图标与界面取舍

**首次引导。** 参考 [Hermes Agent 桌面引导](https://github.com/NousResearch/hermes-agent/blob/main/apps/desktop/src/components/onboarding/guide.tsx)与[统一图标入口](https://github.com/NousResearch/hermes-agent/blob/main/apps/desktop/src/lib/icons.ts)。行鉴让提示跟随真实按钮，点击后直接操作示例。图标使用圆角线条，真实数据与文件名中的字符照原文显示。

**大文件。** [DuckDB 的临时空间问题](https://github.com/duckdb/duckdb/issues/16213)和 [HandBrake 的容量反馈](https://github.com/HandBrake/HandBrake/issues/5612)促使我们把工作盘放到对账前。参考 [GNOME 进度指引](https://developer.gnome.org/hig/patterns/feedback/progress-bars.html)，按可测量的阶段给出进度，避免靠输入体积猜测总耗时或空间需求。

[Wealthfolio 用户](https://github.com/wealthfolio/wealthfolio/issues/1643)反馈无法保存 CSV 配对模板，[Portfolio Performance 用户](https://github.com/portfolio-performance/portfolio/issues/1607)提到反复导入需要重选格式。参考 [OpenRefine 的可复用操作](https://openrefine.org/docs/manual/running)和 [Actual Budget 的列名预览](https://actualbudget.org/docs/transactions/importing/)，行鉴将规则保存到用户选择的文件，并在应用前提供只读明细，便于检查排除项和文件方向。

**读取格式。** [Rainbow CSV 用户](https://github.com/mechatroner/vscode_rainbow_csv/issues/127)反馈 GBK 文件被当成 UTF-8，[WinMerge 用户](https://github.com/WinMerge/winmerge/issues/3602)希望窗口能解释编码问题。参考 [LibreOffice 的文本导入](https://help.libreoffice.org/latest/en-US/text/shared/00/00000208.html)，行鉴把编码和分隔符放在一起，每份文件单独调整。文件卡片保留当前选择，重试先展示新样本。对账比较解码后的文本，仅编码变化不会计成字段修改。

**列范围。** [WinMerge 的工单](https://github.com/WinMerge/winmerge/issues/2199)提到仅原表存在第 41 列，[csvdiff 用户](https://github.com/aswinkarthik/csvdiff/issues/23)希望在 50 列中只排除两列。行鉴把排除放在对账之前，审阅中的筛选只改变显示。组合键用编号保留选取顺序，参考 [Power Query 的多列合并](https://learn.microsoft.com/en-us/power-query/merge-queries-overview)。

**复核位置。** CSVLens 用户希望[从当前位置查找](https://github.com/YS-L/csvlens/issues/173)、[清除筛选后保留选中行](https://github.com/YS-L/csvlens/issues/170)，也有人提出[只查当前记录](https://github.com/YS-L/csvlens/issues/145)。Rainbow CSV 用户遇到过[展开长表头后跳回顶部](https://github.com/mechatroner/vscode_rainbow_csv/issues/260)。行鉴分别保留来源记录和字段位置，让全文搜索与字段名筛选独立工作。

**长字段。** [WinMerge 用户报告](https://github.com/WinMerge/winmerge/issues/2050)指出长行里的差异容易落在屏幕外，[DBeaver 用户](https://github.com/dbeaver/dbeaver/issues/42336)希望长单元格可以换行。行鉴保留紧凑的记录列表，在打开字段详情时才计算第一个不同码点。关闭弹窗按 [W3C 对话框交互指南](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/)恢复焦点，报告在[强制颜色模式](https://developer.mozilla.org/en-US/docs/Web/CSS/Reference/At-rules/%40media/forced-colors)使用系统高亮色和对应文字色。

**真实使用问题。** 其他桌面应用的用户曾报告[同形图标容易误点](https://github.com/openai/codex/issues/32096)、[深色底辨识困难](https://github.com/super-productivity/super-productivity/issues/6600)和[高分屏图标模糊](https://github.com/anefzaoui/misterdownloadmanager/issues/3521)。行鉴用双栏账行和跨栏的线条勾表达对账，把放大镜留给查找。桌面与报告共用[同一份图稿](../assets/desktop/rowlens.svg)，按[系统图标尺寸](https://learn.microsoft.com/en-us/windows/apps/design/style/iconography/app-icon-construction)单独调整小尺寸的间距和笔画。

**颜色与层级。** 针对[红绿色觉差异影响复核](https://github.com/openai/codex/issues/10492)的反馈，四类差异都配有文字与不同形状的符号。控件轮廓参考 [W3C 非文本对比度指南](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html)。借鉴 [Linear 的界面调整](https://linear.app/now/behind-the-latest-design-refresh)和 [Mobbin 的导入导出案例](https://mobbin.com/explore/web/flows/importing-exporting)，优先展示当前任务，保留稳定的列宽和按钮位置。

**视觉参考。** [Awwwards 的 MailStrike 案例](https://www.awwwards.com/sites/mailstrike)用同一图形串联多个场景，[Curated 收录的 Amie](https://curated.design/sites/s/2250/)控制强调色的使用。行鉴将双栏图形延续到导入插画。鼠标触发的页面切换使用 135 毫秒过渡，连续按键选行即时响应，设置中可减少动效。
