<p align="center">
  <img src="assets/icons/macos/AppIcon.png" width="96" alt="">
</p>

<h1 align="center">Codex Switch</h1>

<p align="center">
  从 Mac 菜单栏或 Windows 系统托盘切换 Codex 账号，保留本机项目和历史记录。
</p>

<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong><br>
  <a href="#快速开始">快速开始</a> ·
  <a href="#切换账号">切换账号</a> ·
  <a href="#本地数据">本地数据</a> ·
  <a href="#常见问题">常见问题</a> ·
  <a href="CHANGELOG.md">更新日志</a>
</p>

![Codex Switch 预览窗口，示例账号卡片并排显示套餐、已用比例、剩余额度和重置倒计时](assets/readme/accounts.png)

如果你在同一台电脑上使用个人和工作账号，无需逐个切换就能查看各自的剩余额度。切换后，两个账号共用本机的 Codex 历史记录，各自的 ChatGPT 桌面数据仍然分开保存。

- **查找账号**　给账号加上「个人」「工作」等备注，按邮箱、昵称或备注搜索。
- **比较用量**　查看 5 小时和 7 天用量，点击卡片上的刷新按钮可单独更新。Pro 卡片仅显示 7 天用量。服务提供重置时间时，卡片会显示倒计时。
- **从菜单栏或托盘切换**　右键点按图标，菜单首项是 **新增账号**。下方最多显示 8 个最近使用的账号，当前账号排在账号列表首位。左键点按可显示或隐藏主窗口。

## 快速开始

当前为**开发预览版**，界面为简体中文。

| 平台 | 当前支持 |
| --- | --- |
| macOS · Apple Silicon | 账号登录、菜单栏切换、用量查询 |
| Windows · x64 | 已接入登录、托盘切换和用量查询，待[真机验收](docs/windows.md) |

### Windows x64 免安装版

从 [Releases](https://github.com/bprag/codex-switch/releases) 选择提供 `Codex-Switch-版本-x64.zip` 的版本。将 ZIP 全部解压到固定目录，双击 `codex-switch.exe`。需要桌面图标时，右键该文件创建快捷方式。使用真实账号仍需为当前 Windows 用户安装 Microsoft Store 版 Codex。

**更新时请先按 Ctrl+Q 退出旧版。** ZIP 版可直接替换解压目录中的 EXE。第一次从 MSI 版迁移时，请解压到新目录，并将快捷方式指向新 EXE。两个版本共用本机数据，卸载旧 MSI 会清除这些数据，保留账号时请勿卸载。

### 从源码体验示例账号

安装 Rust（CI 使用 Rust 1.97.1）。macOS 需要 Xcode 命令行工具，Windows x64 需要 MSVC C++ 构建工具和 Windows SDK。在仓库根目录运行以下命令。

```sh
cargo run --locked -- --preview
```

预览模式在临时目录中创建 1,000 个示例账号，使用模拟用量，禁用真实登录和切换。

试试搜索 `luna001`，选择 **… → 编辑备注**，输入「个人」并点击 **保存**。再搜索「个人」，就能找到同一张卡片。按 **⌘Q**（Windows 用 **Ctrl+Q**）退出预览，两种模式不能同时运行。

### 添加自己的账号

macOS 使用 `/Applications/ChatGPT.app`。Windows 使用 Microsoft Store 版 Codex（`OpenAI.Codex`），目前仅适配本机 Windows 登录目录，不支持 WSL。Codex Switch 使用其中自带的 Codex CLI。每个 Codex 目录仅支持一个以文件方式保存的 ChatGPT 登录。

ZIP 版直接打开 EXE。从源码启动时，在仓库根目录运行以下命令。

```sh
cargo run --locked
```

首次启动时，Codex Switch 会在后台核对并导入 Codex 当前登录的账号，无需关闭客户端或重新登录。如果未登录或暂时无法核验，列表会保持为空，下次正常启动时再试。已有账号或手动移除过账号后，应用不会再自动导入。完整卸载后重新安装会再次检测。

要添加其他账号，右键点按菜单栏或系统托盘图标，选择 **新增账号**，在浏览器中完成登录。也可以点击主窗口右上角的 **＋** 或按 **⌘N**（Windows 用 **Ctrl+N**）。应用核对用户和工作区后，账号卡片就会出现在列表中。**添加账号不会切换当前登录。**

## 切换账号

> [!IMPORTANT]
> 所有账号共用 `~/.codex`，Windows 下为 `%USERPROFILE%\.codex`。切换账号时，**桌面端和使用该目录的 Codex CLI 都会改用新账号**。下一个账号可能访问本机项目、历史记录、设置和目录中的密钥。
>
> 继续已有的 Codex 对话时，上下文可能通过新账号发送。如需严格隔离，请使用不同的系统用户。

1. **保存工作，等待任务完成**，再关闭使用同一目录的其他 Codex CLI 进程。管理器无法检测所有运行中的任务。
2. 右键点按菜单栏或系统托盘图标并选择目标账号。若列表中没有该账号，选择 **打开主窗口**，搜索后点击卡片上的双箭头。
3. 如果 ChatGPT 正在运行，管理器会先请求它正常退出，再打开所选配置。在官方客户端中**核对账号和工作区**后再继续工作。

## 本地数据

| 数据 | 保存方式 |
| --- | --- |
| Codex 项目、历史记录和设置 | 所有账号共用 `~/.codex`。 |
| 登录文件 | 切换时，管理器在 `~/.codex` 和 `~/.codex-switch` 下的账号目录之间移动 `auth.json`，不解析令牌。 |
| ChatGPT 桌面数据 | 每个账号使用独立的数据目录，普通 ChatGPT 聊天不会合并。 |
| 账号资料和备注 | 保存在 SQLite 数据库中，macOS 目录为 `~/Library/Application Support/CodexSwitch/`，Windows 为 `%LOCALAPPDATA%\CodexSwitch`，未做应用层加密。 |

## 常见问题

<details>
<summary>从菜单栏或托盘切换后没有反应，去哪里看原因？</summary>

右键点按菜单栏或系统托盘图标，选择 **打开主窗口** 查看提示。如果 ChatGPT 拒绝退出或等待超时，管理器会停止切换。点击 **停止等待** 无法撤回已经发出的退出或启动请求，请先核对官方客户端中的当前账号。

</details>

<details>
<summary>为什么关闭窗口后仍提示管理器在运行？</summary>

菜单栏或系统托盘图标可用时，关闭窗口只会隐藏管理器。右键点按图标并选择 **退出**，或在主窗口按 **⌘Q**（Windows 用 **Ctrl+Q**），即可结束当前实例。

</details>

<details>
<summary>移除账号会退出登录吗？</summary>

不会。选择 **… → 移除账号** 会删除该账号的本地资料和凭据引用，并清除管理器的数据库备份。登录文件、配置目录和会话仍会保留。

</details>

<details>
<summary>如何卸载？退出或卸载会恢复原账号吗？</summary>

退出或移除程序都不会恢复原账号。清除本地数据前，请切换到希望继续使用的账号，再退出官方桌面客户端。**清理会保留 Codex 当前登录、项目和历史记录，其他账号需要重新登录。**

- **macOS** 在屏幕顶部的应用菜单中选择 **卸载 Codex Switch…**，点击 **卸载并清除数据**。清理完成后，应用会移到废纸篓。
- **Windows ZIP 版** 按 **Ctrl+Q** 退出后删除解压的 EXE 和快捷方式，本机数据会保留。如需同时清理数据，请先右键托盘图标，选择 **清除本地数据… → 清除数据并退出**，再删除 EXE。

确认清除本地数据后，管理器会永久删除账号列表、备注、设置、备份及凭据，并清除用户目录下 `.codex-switch` 中的暂存登录和独立桌面配置，包括已从列表移除的账号。恢复应用无法找回这些数据。

</details>

## 参与开发

[贡献指南](CONTRIBUTING.md) · [架构导览](docs/architecture.md) · [报告问题](https://github.com/bprag/codex-switch/issues/new?template=bug.md) · [MIT 许可证](LICENSE)

反馈问题时，请使用示例账号并附上复现步骤。请勿上传真实登录文件、数据库或会话内容。
