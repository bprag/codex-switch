# 参与开发

模块入口见[架构导览](docs/architecture.md)。请使用合成账号和临时目录，提交时说明改动目的、测试环境和脱敏后的结果。请勿上传真实账号资料、登录文件、数据库或日志。

## 构建与检查

项目使用 Rust 2024，CI 使用 Rust 1.97.1。macOS 需要 Apple Silicon 和 Xcode Command Line Tools。Windows x64 需要 MSVC C++ 构建工具和 Windows SDK。请将依赖变更与对应的 Cargo.lock 一起提交。

提交 PR 或推送到 `main` 后，在 Actions → CI 查看结果。合并时看 `CI gate` 的摘要，里面列出每项检查的预期和实际结果。普通分支可手动运行 CI。触发规则、命名和分支保护见 [CI 与发布](docs/ci-cd.md)。

本地可运行以下检查。

```sh
actionlint
shellcheck .github/scripts/*.sh
bash .github/scripts/test-plan-ci.sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --workspace --locked
```

依赖检查可以在 Actions → Dependency Audit 单独运行。本地安装 cargo-audit 和 cargo-deny 后，执行 `cargo audit` 和 `cargo deny --locked check`。

测试中的模拟结果只证明对应的代码路径。请先阅读标记为 `#[ignore]` 的测试，确认环境和涉及的外部进程后再单独运行。

Windows 真实桌面验收可从 Mac 连接 Windows 365。详见 [Windows x64 验收](docs/windows.md)，其中包含环境检查、示例预览和双账号往返步骤。

## 数据与平台边界

- 窗口和托盘共用 `src/service/`。平台适配器不得根据 CLI 身份推断桌面任务空闲。
- 建库脚本位于 [schema.sql](src/store/schema.sql)。脚本内容参与数据库格式校验，即使只修改空白也会改变摘要。请使用临时数据库测试首次创建、再次打开及备份。
- 登录、退出、切换和卸载需要在有授权的隔离环境中验证。请分别记录原生测试与模拟测试的结果。

## 打包与发布

`cargo xtask package` 在当前平台生成发布包，输出到 `target/packages/`。macOS 也可运行 `cargo xtask package debug` 构建调试应用。Windows 使用系统自带的 tar.exe 将 codex-switch.exe 单独打包为 ZIP。当前 macOS 包使用 ad-hoc 签名，未经公证，Windows 包没有发行者签名。

发版前可在 Actions → Release → Run workflow 选择分支，输入拟发布的标签（例如 `v1.0.0-beta.2`）。在 `Preview` 运行中查看两个发布包的文件名，从 Artifacts 下载。演练不会创建标签或发布 GitHub Release。

推送版本标签后，Release 会重新校验标签和验收记录，执行完整 CI 并打包。发布前还会检查两个发布包是否齐全，以及标签是否仍指向本次构建的提交。

标签中的基础版本必须与根目录 `Cargo.toml` 的工作区版本一致。以 `1.0.0` 为例：

- **预发布版**用 `v1.0.0-beta.1`，序号从 1 开始，不加前导零。跳过人工验收，发布 Apple Silicon Mac 的 DMG 和 Windows x64 的 ZIP，标为 Pre-release。序号体现在标签和两份发布附件的文件名中，应用内版本仍为 `1.0.0`。
- **正式版**用 `v1.0.0`，发布 macOS arm64 的 DMG 和 Windows x64 的 ZIP。两个平台均需完成真实双账号免登录往返，由评审在 `packaging/approval.json` 中记录对应版本的验收结论和脱敏证据。请勿用模拟测试代替签收。

发布 Beta 前，用 `git tag --list 'v1.0.0-beta.*'` 和 `git ls-remote --tags origin 'v1.0.0-beta.*'` 核对本地及远端已用序号。假设下一个可用标签是 `v1.0.0-beta.2`，先运行 `GITHUB_REF_NAME=v1.0.0-beta.2 cargo xtask check-release`。确认当前提交后，执行 `git tag v1.0.0-beta.2` 和 `git push origin v1.0.0-beta.2`。发布正式版时将标签换成 `v1.0.0`。
