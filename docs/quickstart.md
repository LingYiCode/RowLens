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
3. 在「全部差异」按 `Ctrl+F`，输入 `SO-240112`。连续按三次回车定位新表源记录 `#10`。按 `Shift+Enter` 回到上一条，按 `Esc` 关闭查找。macOS 用 `⌘` 替代 `Ctrl`。
4. 按 `Ctrl+Shift+F` 输入「单价」，用 `↑ ↓` 逐条核对。按回车返回列表并保留筛选，按 `Esc` 关闭字段筛选。按 `Ctrl+G` 跳到当前分类的指定序号。
5. 选择 **导出结果**。保存全部差异时，若已筛选分类，请取消勾选 **仅导出当前分类** 并选择 CSV。请用新文件名保存。
6. 点击 **新建**，拖入自己的两份 UTF-8 文件。原始表头可乱序，列名应一致且唯一。按 `Ctrl+F` 搜索列名，回车切换勾选。按 `F6` 切到匹配顺序，用 `Shift+↑/↓` 调整组合键。

## 离线报告

HTML 最多收录 5,000 条差异，内嵌数据上限为 16 MiB。按 `/` 全文搜索收录的记录，按回车切换命中项。按 `Ctrl+Shift+F` 可筛选字段名，全文搜索仍包含隐藏列。窄屏下点一条记录打开详情。

## 大文件

在右上角的设置里选择空间充足的临时目录。排序缓冲默认为 48 MiB，解析、索引和界面另占内存。处理期间按 `Esc` 可取消，正常退出时会清理临时索引。请勿同时编辑原始文件。

若遇到重复键、空键或字段数异常，请先检查「待确认」里的来源和记录号。导出文件含业务数据，分享前请检查。

## 来源与授权

[图文指南](https://github.com/LingYiCode/RowLens/blob/main/docs/design.md) · [源码与下载](https://github.com/LingYiCode/RowLens) · [反馈问题](https://github.com/LingYiCode/RowLens/issues/new/choose)

本软件使用 Apache License 2.0。请保留随包的 `LICENSE`、`NOTICE`、`LICENSE-Lucide` 和 `THIRD-PARTY-NOTICES.txt`。
