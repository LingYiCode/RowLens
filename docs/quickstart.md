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
3. 选择 **新增**，按 `Ctrl+F`，输入 `SO-240129` 定位同一订单的两笔明细。按 `Ctrl+G` 跳到当前分类的指定序号。macOS 使用 `⌘`。
4. 选择 **导出结果**。若要保存全部差异，请取消勾选 **仅导出当前分类**，选择 CSV。离线 HTML 最多嵌入 5,000 条差异，内嵌数据上限为 16 MiB。请用新文件名保存。
5. 点击 **新建**，拖入自己的两份文件。原始表头可乱序，列名应一致且唯一。支持 UTF-8 编码，按原始文本比对，前导零会保留。

## 大文件

在右上角的设置里选择空间充足的临时目录。排序缓冲默认为 48 MiB，解析、索引和界面另占内存。处理期间按 `Esc` 可取消，正常退出时会清理临时索引。请勿同时编辑原始文件。

若遇到重复键、空键或字段数异常，请先检查「待确认」里的来源和记录号。导出文件含业务数据，分享前请检查。

## 来源与授权

[图文指南](https://github.com/LingYiCode/RowLens/blob/main/docs/design.md) · [源码与下载](https://github.com/LingYiCode/RowLens) · [反馈问题](https://github.com/LingYiCode/RowLens/issues/new/choose)

本软件使用 Apache License 2.0。请保留随包的 `LICENSE`、`NOTICE`、`LICENSE-Lucide` 和 `THIRD-PARTY-NOTICES.txt`。
