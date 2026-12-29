<p align="center">
  <img src="assets/icons/macos/AppIcon.png" width="104" alt="">
</p>

<h1 align="center">Codex Switch</h1>

<p align="center">
  切换 Codex 账号，保留本机项目和历史记录。<br>
  <a href="README.md">English</a> · <strong>简体中文</strong>
</p>

Codex Switch 是一款本地桌面应用，适合在同一台 Mac 上使用多个 Codex 账号的人。你可以给账号加备注、查看用量，也可以直接从菜单栏切换账号，无需打开管理器窗口。

**当前为开发预览版。** 真实双账号往返切换尚待验证。应用界面为简体中文。

| 平台 | 当前状态 |
| --- | --- |
| macOS · Apple Silicon | 已实现账号登录、切换和用量查询。 |
| Windows · x64 | 已实现窗口和托盘，暂不支持登录、切换和用量查询。 |

## 在 Mac 上可以做什么

- **快速找到账号。** 按邮箱、昵称或自定义备注搜索。保存登录时，应用会同时核对用户和工作区。
- **切换前先看用量。** 查看 5 小时和 7 天的用量，以及服务提供的重置时间。点击账号行的刷新按钮即可单独更新。
- **从菜单栏切换。** 直接选择最近使用的账号，或在完整列表中查找。若 ChatGPT 正在运行，管理器会先请求它正常退出，再打开所选配置。

## 切换前请注意

> [!IMPORTANT]
> 所有账号共用 `~/.codex`。切换会同时改变**桌面应用和使用该目录的 CLI** 的当前登录。下一个账号可能接触到本机历史、项目、设置和目录中存放的密钥。

各账号使用独立的 ChatGPT 桌面数据目录，管理器不会合并普通 ChatGPT 聊天。继续一段 Codex 对话时，上下文可能通过新账号发送。需要严格隔离时，请使用不同的系统用户。

请先保存工作，等待任务完成，并关闭使用同一目录的其他 Codex CLI 进程。管理器无法识别所有运行中的任务。如果 ChatGPT 拒绝退出或等待超时，管理器会停止切换。

## 从源码体验

在 Apple Silicon Mac 上安装 Xcode Command Line Tools 和 Rust。项目的 CI 使用 Rust 1.97.1。在仓库根目录运行以下命令，即可用临时目录中的三个示例账号预览界面。

```sh
cargo run --locked -- --preview
```

在菜单栏选择 **退出 Codex Switch**，结束预览。使用真实账号前，请将官方客户端安装到 `/Applications/ChatGPT.app`，然后运行以下命令。

```sh
cargo run --locked
```

1. 点击 **新增账号**，在浏览器中完成 Codex 登录。
2. 点击 **… → 编辑备注**，给账号起一个容易区分的名字。
3. 点击 **切换**，或从菜单栏选择账号。继续工作前，请在官方应用中核对当前身份。

## 登录文件存在哪里

Codex Switch 支持每个 Codex 目录使用单个 ChatGPT 登录的文件存储模式。切换时，管理器在 `~/.codex` 和 `~/.codex-switch` 下的账号目录之间移动 `auth.json`，不解析其中的令牌。账号资料和备注保存在本地 SQLite 数据库中，未做应用层加密。

从列表移除账号后，登录文件和配置目录仍保留在磁盘上。退出或卸载管理器不会恢复上一次登录。卸载前，请先切换到希望继续使用的账号。

[参与开发](CONTRIBUTING.md) · [架构导览](docs/architecture.md) · [MIT 许可证](LICENSE)
