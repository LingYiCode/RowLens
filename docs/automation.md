# GitHub 构建与发布

工作流位于 `.github/workflows/`。使用 GitHub 托管运行器与内置令牌，无需配置个人访问令牌。主分支为 `main`。

| 工作流 | 触发条件 | 输出 |
| --- | --- | --- |
| [CI](../.github/workflows/ci.yml) | 拉取请求、推送到主分支、手动执行 | 三端构建、对账与报告测试、原生窗口验收。Linux 额外运行 actionlint、Clippy、格式和 Chrome 离线交互测试 |
| [Packages](../.github/workflows/release.yml) | 手动执行或推送形如 `v1.2.3` 的版本标签 | Windows 安装程序、三端压缩包、SHA-256 校验值。仅版本标签推送发布 Release |
| [Dependency audit](../.github/workflows/audit.yml) | 主分支的锁文件或审计配置变化、手动执行 | Cargo 与 npm 安全公告检查，不改依赖、不创建提交或 PR |

## 手动打包

在 Actions → Packages → Run workflow 选择分支和平台。也可以在已登录 GitHub CLI 的本地仓库运行以下命令。

```sh
gh workflow run release.yml --ref main -f platform=windows
gh run list --workflow release.yml --limit 5
```

平台可选 `all`、`windows`、`linux`、`macos`。手动打包在所选平台复用 CI，以 release 配置测试、构建并验收实际二进制。工作流运行页提供 14 天的制品下载。解开外层制品后，每份安装程序或压缩包都附有对应的 `.sha256` 文件。

| 运行器 | 架构 | 产物 |
| --- | --- | --- |
| Windows 2025 | x64 | 安装程序和 ZIP 均包含 `rowlens.exe` 和 `rowlens-desktop.exe` |
| Ubuntu 24.04 | x64 | tar.gz 中有 `rowlens` 和 `rowlens-desktop` |
| macOS 26 | Apple Silicon | tar.gz 中有 `rowlens` 和 `RowLens.app` |

Windows 构建没有代码签名。macOS 应用仅使用本机临时签名，未做开发者签名或公证。安装程序和归档里的 `README.md` 均来自 [docs/quickstart.md](quickstart.md)，打包前请同步说明。

### Windows 安装验收

[打包脚本](../.github/scripts/package.py)从同一目录生成 ZIP 和 `RowLens-v版本号-setup-x64.exe`。目录只含两个可执行文件、使用说明和四份许可及声明文件。[Windows 构建脚本](../installer/windows/build.ps1)使用 [Windows 2025 运行器](https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md)自带的 .NET Framework 编译器生成当前用户安装向导和卸载程序。安装版额外包含 `RowLens-Uninstall.exe`，仅在当前账户登记卸载入口。

仅在 GitHub 托管的 Windows 打包作业中运行[普通用户验收](../tests/windows-installer.ps1)。拉取请求和常规 CI 不创建测试账户。请勿在个人电脑上运行此脚本。

- 手动预演先用七个小文本文件检查安装、升级、修复和卸载，尽早发现文件权限问题。测试文件不执行，也不进入正式制品。
- 手动预演和版本标签都完整验证实际安装包。隔离的标准账户逐一核对安装目录与 ZIP 内的七个文件，启动桌面与 CLI，检查引导、升级、快捷方式、卸载和个人数据保留。

卸载入口退出后，当前账户本地临时目录中的工作副本会完成移除。验收需等待卸载结束，再核对安装目录、快捷方式、卸载登记及用户文件。工作副本留在临时目录，由系统管理。

手动打包后可下载独立的 `installer-preview` 制品，检查向导布局。预览仅含测试窗口，保留 7 天，不进入正式安装程序、压缩包或发布附件。

### 三端程序验收

工作流解压归档后运行真实二进制，完成以下检查。

- 核对内置订单汇总、改名列及排除项，比较不同输入编码产生的导出结果。坏字符须报告文件侧别、逻辑记录号及原文件字节位置，不能留下部分汇总。
- 用混合编码样例保存规则，核对列名、键序与排除项。检查覆盖保护、表头变更及规则与手工参数产生的导出是否一致。
- 启动 GPUI 窗口，验证选键、查找、字段筛选、配对与只读复核。检查读取格式恢复、载入规则后的取消与确认、查看规则明细后返回的键盘焦点。
- 在真实窗口中依次定位六个引导目标，核对示例单价和重播后的原工作区。后台任务返回模拟空间不足错误，分别检查工作盘、导出与规则保存的恢复入口。
- Windows 核对桌面端与命令行的 `asInvoker` 清单，再将子进程的 `TMP` 和 `TEMP` 指向无效位置，核对示例、对账和引导。显式指定无效工作盘必须报错并保留原路径状态。
- 核对 `--progress` 与 JSON 的输出通道。在 Unix 测试中向临时对账进程发送中断信号，检查退出码、临时文件清理与已忽略的挂机信号。
- 全平台构建另设作业，逐字节比较三端的 `demo.csv`、`demo.html`、`scope.json`、`scope.csv` 和 `scope.html`。这些合成订单的导出样本保留 7 天。发布前还应人工检查不同缩放比例、原生菜单、文件选择器和导出位置。

构建时先用 [cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) 准备目标平台的依赖缓存。打包脚本随后离线读取 Cargo 依赖树，生成 `THIRD-PARTY-NOTICES.txt`。该文件按平台列出 Rust 依赖、版本、许可标识和来源。相同许可正文只保存一份，缺少本地许可正文时会提示查阅源码。

## 发布与校验

1. 同步根包、`crates/reconcile` 和 `package.json` 的版本及两个锁文件。按版本提交中文说明，例如 [v0.6.1.md](../.github/releases/v0.6.1.md)，核对下载链接和使用限制。
2. 在候选提交上运行 CI、Dependency audit 和全部平台的 Packages。核对测试、解压验收和跨平台比对结果，确认后推送指向该提交的 `v主版本.次版本.补丁` 标签。标签须与根 `Cargo.toml` 一致。
3. 标签触发三端重新构建。发布任务只检出该提交中的 `.github/releases/`，优先使用与标签同名的 Markdown 文件。文件缺失时由 GitHub 自动生成说明。若文件为空或是符号链接，发布会停止。
4. 工作流验证安装程序和三个归档的 SHA-256，再用 [gh release create --verify-tag](https://cli.github.com/manual/gh_release_create) 同时发布这四份文件及 `SHA256SUMS`。工作流不会创建标签、提交或覆盖已有发布。发布后从公开页面下载并逐个核验。

在下载目录核对所需平台的哈希值，Windows 可使用 `Get-FileHash -Algorithm SHA256 文件名`，Linux 用 `sha256sum 文件名`，macOS 用 `shasum -a 256 文件名`。对照 Release 中的 `SHA256SUMS`。单个平台打包失败时，在 Actions 重跑失败的作业即可。

## 权限与维护

- 只有标签的发布任务有 `contents: write`。其他任务只读，检出步骤不保留凭据，缓存仅包含依赖下载。
- 若需要阻止未通过检查的合并，可在分支规则中添加 `Test ubuntu-24.04`、`Test windows-2025`、`Test macos-26` 和 `Compare exported bytes across platforms`。工作流不会自行修改仓库规则。
- 升级 Actions 时核对上游标签对应的完整提交 SHA。更新 actionlint 或 cargo-audit 时同步更新校验值。审计结果需由维护者评估和处理。
- 平台依赖参考 [GPUI 构建说明](https://github.com/zed-industries/gpui/tree/main/docs/src/platforms)，运行器标签参考 [GitHub 官方列表](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)。
