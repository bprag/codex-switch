# 从 Mac 验收 Windows x64 版

日常回归继续使用仓库现有的 GitHub Actions。Windows 365 云电脑用于检查真实桌面交互、官方客户端和双账号往返。以下操作也适用于独立的 Windows x64 测试机。

## 验证 ZIP 发布包

使用同一 Windows 用户登录。下载本次构建的 `Codex-Switch-版本-x64.zip`，确认来源并遵守设备安全策略。若已安装旧 MSI，按 Ctrl+Q 退出旧程序，保留原安装和数据。旧 MSI 的卸载器会清理两个版本共用的数据。

- [ ] 将 ZIP 全部解压到独立目录，确认根目录仅有 `codex-switch.exe`。直接打开，确认无需 Windows Installer。
- [ ] 退出后用新版 ZIP 中的 EXE 替换旧 ZIP 版 EXE。重新打开，核对测试账号和备注仍在，快捷方式指向新文件。
- [ ] 在一次性测试账户中打开托盘的「清除本地数据…」，先取消并确认数据保留。仅在确认测试数据可删除时选择「清除数据并退出」，确认程序退出、EXE 仍在、当前 Codex 登录和项目保留。

以下源码验收步骤适用于开发环境。

## 1. 准备云电脑

1. 在 Mac 浏览器打开 [Windows 365](https://windows.cloud.microsoft/)，登录已分配云电脑的账号，选择“在浏览器中打开”。如需帮助，参阅[微软连接指南](https://learn.microsoft.com/en-us/windows-365/end-user-access-cloud-pc)。
2. 确认使用 Windows x64 测试桌面，并能从 Microsoft Store 安装官方 Codex（`OpenAI.Codex`）。如果组织策略禁止安装或桌面端无法打开，先暂停验收。仅有独立 CLI 或 WSL 环境无法验证本项目的桌面切换。
3. 将当前源码 ZIP 通过获准的方式传入云电脑，解压到本地短路径，例如 `C:\work\codex-switch`。使用含有 `Cargo.toml` 和 `scripts` 的目录。未推送的修改不会出现在 GitHub 仓库下载包中。
4. 在云电脑安装 Visual Studio Build Tools 的“使用 C++ 的桌面开发”工作负载（含 x64 MSVC 和 Windows SDK），以及 [Rust](https://rustup.rs/) 的 x64 MSVC 工具链和 Clippy。仓库 CI 使用 Rust 1.97.1。使用独立的普通测试用户，保持默认 Codex 目录，不要复制 Mac 的登录文件。

## 2. 检查环境并运行预览

在云电脑上打开 **64 位 Windows PowerShell**，进入解压后的项目根目录。以下第一条命令仅检查架构、Store 包、程序路径和 Rust 主机类型。第二条依次运行 Clippy、工作区测试和一次临时空目录的内置 CLI 测试。全部通过后会打开示例账号窗口。

```powershell
.\scripts\verify-windows.ps1
.\scripts\verify-windows.ps1 -Preview
```

首次构建需要下载依赖。脚本遇到失败会停止，不安装软件、不提交验收结论，也不会自动启动真实账号模式。若云电脑策略限制脚本运行，可在确认环境后按顺序手动执行下列命令，任一步失败就停止。确认第三条命令输出 **1 passed**。

```powershell
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
cargo test --locked --lib -- --ignored --exact platform::windows::tests::store_cli_reads_a_disposable_empty_login
cargo run --locked -- --preview
```

- [ ] 搜索 `luna001`，编辑备注，按备注重新搜索。
- [ ] 检查 5 小时和 7 天用量、单卡刷新、重置倒计时及明暗主题。Pro 卡片只显示 7 天用量。
- [ ] 将图标放在任务栏折叠区，收起面板并等待 15 秒，确认没有托盘警告。首次点击「×」应隐藏窗口。展开折叠区，左键应能恢复窗口，右键应能打开菜单。确认新增和切换不会操作真实账号。
- [ ] 在独立测试桌面重启 Windows 资源管理器，确认管理器能恢复托盘且只有一个可用图标。若托盘暂时无法连接，隐藏的主窗口应重新显示，恢复后提示应自动消失。

在云电脑里按 Ctrl+Q，或右键托盘选择「退出」。托盘可用时，仅关闭窗口会保留进程。

## 3. 人工验收双账号往返

仅使用获准的测试账号。所有账号共享 `%USERPROFILE%\.codex` 下的项目、历史、设置和可能存在的密钥。切换也会影响使用该目录的 CLI。请先保存工作、等待任务完成并关闭其他 Codex CLI。

```powershell
cargo run --locked --target x86_64-pc-windows-msvc
```

- [ ] 首次运行前在官方客户端登录 A。保持客户端打开，确认管理器在后台自动导入 A，账号卡片和托盘标记正确，没有弹窗或客户端重启。重启管理器后 A 仍只有一条。
- [ ] 从托盘选择「新增账号」添加 B。核对邮箱、工作区、真实用量及单卡刷新。添加、取消或重复登录均不应切换当前账号。
- [ ] 从卡片切到 A。在官方客户端里确认账号与工作区，创建一条无敏感内容的测试会话并等待完成。
- [ ] 隐藏管理器，从托盘切到 B。确认管理器仍隐藏，官方客户端正常退出并重启，无需重新登录。核对工作区和测试会话，确认托盘菜单首项仍是「新增账号」，B 排在账号列表首位且已勾选。
- [ ] 从主窗口切回 A。再次确认无需登录、账号和工作区正确、测试会话仍在、托盘勾选更新。任一方向需要重新登录或手动恢复，记为未通过。

若官方客户端关窗后仍驻留托盘，确认管理器等待超时并停止。记录现象，从官方客户端托盘正常退出后再排查。若已启动却未确认配置，先核对实际账号和工作区。请勿删除登录文件、放宽权限或强制结束进程来绕过检查。

## 4. 留存结果与清理测试环境

记录 Windows 版本、客户端版本、源码包校验值、自动测试、预览及 A → B → A 的分别结果。只保存脱敏后的错误提示。不要上传账号资料、登录文件、数据库、会话或令牌。正式发布仍按[贡献指南](../CONTRIBUTING.md)单独评审，脚本不会修改 `packaging/approval.json`。

验收结束后，按测试环境的账号管理要求退出测试账号并清理会话。退出管理器不会恢复原账号或清除登录。管理器数据库位于 `%LOCALAPPDATA%\CodexSwitch`，暂存登录和独立桌面数据位于 `%USERPROFILE%\.codex-switch`。
