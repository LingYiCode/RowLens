# 从导入到复核

点击「载入示例」后，可以用同一组订单试选匹配键、查找记录、导出报告。末尾的宽表示例另用 500 列合成数据演示。macOS 请用 `⌘` 替代文中的 `Ctrl`。

## 选表

左侧 A 是原表，右侧 B 是新表。字母与紫、绿两色从导入一直沿用到字段对照。可以同时选择两份文件，也可以分开拖入。方向选反时，在预览页点击中间的交换按钮。

![导入原表和新表](images/import.png)

## 确认匹配键

预览并排显示同名列，两边的样本仍按各自文件顺序排列。按 `Ctrl+F` 搜索列名，按回车切换勾选。右侧「匹配顺序」始终保留已选列。按 `F6` 切到该面板，使用 `Shift+↑/↓` 调整组合键顺序，或用 `Delete` 移除。

示例使用「订单号」和「明细编号」共同确定一条记录。若底部提示重复或空键，点击提示可定位相应样本。样本检查仅覆盖预览记录，点击「开始对账」才会核对全表。

![按原表和新表的样本选列，在右侧调整匹配顺序](images/setup.png)

## 审阅差异

左侧列出差异，右侧对照当前记录的各个字段。摘要展示第一处变化，并注明其余变更列数。待确认的记录保留来源和逻辑记录号，即使键相同也能辨别。勾选「只看变化」可隐藏相同字段。

![对账差异和两侧字段](images/review.png)

### 查找重复订单

在「全部差异」中按 `Ctrl+F`，输入 `SO-240112` 并按回车。用 `Enter` 或 `Shift+Enter` 在三个命中项之间循环。第 3 条命中是新表源记录 `#10`，在完整列表中排第 6。切到「待确认」再返回「全部差异」，选中的仍是新表这条记录。

![查找重复订单，右侧显示新表源记录 10](images/find.png)

按 `Esc` 关闭查找。要跳到当前分类的指定序号，按 `Ctrl+G`。点击「调整对账」返回选列，点击「新建」清空工作区。

### 连续核对同一列

在右侧底部点击「筛选字段」或按 `Ctrl+Shift+F`，输入「单价」。按 `↑ ↓` 切换订单，按回车把焦点移回列表并保留筛选。若同时开启「只看变化」，单价未变的记录不会显示这一列。按 `Esc` 退出字段筛选，回到刚才查看的字段附近。

## 导出后复核

若已筛选分类，导出前可取消勾选「仅导出当前分类」。保留完整差异请选择 CSV。离线 HTML 最多内嵌 5,000 条差异、16 MiB 数据。按 `/` 可全文检索报告内的主键、字段值和记录号。多个词用空格分隔，记录需同时包含这些词。按回车查找下一条，按 `Shift+Enter` 回到上一条，按 `Esc` 清空搜索。

![在浏览器中离线复核导出的差异](images/report.png)

下图在 500 列的订单中搜索「杭州」，再按 `Ctrl+Shift+F` 输入「结算金额 450」。右侧只显示这一列，左侧全文搜索仍包含隐藏的城市列。清除字段筛选后，报告会回到包含第 450 列的字段页。手机上点一条记录展开[窄屏详情](images/fields-mobile.png)，用上方箭头切换记录。

![用一列结算金额核对 103 条记录](images/fields.png)

## 图标与界面取舍

**复核位置。** CSVLens 用户希望[从当前位置查找](https://github.com/YS-L/csvlens/issues/173)、[清除筛选后保留选中行](https://github.com/YS-L/csvlens/issues/170)，也有人提出[只查当前记录](https://github.com/YS-L/csvlens/issues/145)。Rainbow CSV 用户遇到过[展开长表头后跳回顶部](https://github.com/mechatroner/vscode_rainbow_csv/issues/260)。行鉴分别保留来源记录和字段位置，让全文搜索与字段名筛选独立工作。

**真实使用问题。** 其他桌面应用的用户曾报告[同形图标容易误点](https://github.com/openai/codex/issues/32096)、[深色底辨识困难](https://github.com/super-productivity/super-productivity/issues/6600)和[高分屏图标模糊](https://github.com/anefzaoui/misterdownloadmanager/issues/3521)。行鉴用双栏账行和跨栏的白勾表达对账，把放大镜留给查找。桌面与报告共用[同一份图稿](../assets/desktop/rowlens.svg)，按[系统图标尺寸](https://learn.microsoft.com/en-us/windows/apps/design/style/iconography/app-icon-construction)单独调整小尺寸的间距和笔画。

**颜色与层级。** 针对[红绿色觉差异影响复核](https://github.com/openai/codex/issues/10492)的反馈，四类差异都配有文字与不同形状的符号。控件轮廓参考 [W3C 非文本对比度指南](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html)。借鉴 [Linear 的界面调整](https://linear.app/now/behind-the-latest-design-refresh)和 [Mobbin 的导入导出案例](https://mobbin.com/explore/web/flows/importing-exporting)，优先展示当前任务，保留稳定的列宽和按钮位置。

**视觉参考。** [Awwwards 的 MailStrike 案例](https://www.awwwards.com/sites/mailstrike)用同一图形串联多个场景，[Curated 收录的 Amie](https://curated.design/sites/s/2250/)控制强调色的使用。行鉴将双栏图形延续到导入插画。鼠标触发的页面切换使用 135 毫秒过渡，连续按键选行即时响应，设置中可减少动效。
