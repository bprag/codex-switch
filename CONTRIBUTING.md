# 参与开发

模块入口见[架构导览](docs/architecture.md)。请使用合成账号和临时目录，提交时说明改动目的、测试环境和脱敏后的结果。请勿上传真实账号资料、登录文件、数据库或日志。

## 构建与检查

项目使用 Rust 2024，CI 使用 Rust 1.97.1。macOS 需要 Apple Silicon 和 Xcode Command Line Tools。Windows x64 需要 MSVC C++ 构建工具和 Windows SDK。请将依赖变更与对应的 Cargo.lock 一起提交。

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo build --release --locked
```

依赖检查使用 `cargo audit` 和 `cargo deny check`，需要安装 cargo-audit 和 cargo-deny。测试中的模拟结果只证明对应的代码路径。请先阅读标记为 `#[ignore]` 的测试，确认环境和涉及的外部进程后再单独运行。

## 数据与平台边界

- 窗口和托盘共用 `src/service/`。平台适配器不得根据 CLI 身份推断桌面任务空闲。
- 建库脚本位于 [schema.sql](src/store/schema.sql)。脚本内容参与数据库格式校验，即使只修改空白也会改变摘要。请使用临时数据库测试首次创建、再次打开及备份。
- 登录、退出、切换和卸载需要在有授权的隔离环境中验证。请分别记录原生测试与模拟测试的结果。

## 打包与发布

`cargo xtask package` 在当前平台生成安装包，输出到 `target/packages/`。macOS 也可运行 `cargo xtask package debug` 构建调试应用。Windows 打包需要 WiX CLI 5。当前 macOS 包使用 ad-hoc 签名，未经公证，Windows 包没有发行者签名。

发布工作流通过 `cargo xtask check-release` 核对标签、版本和 `packaging/approval.json`。macOS arm64 和 Windows x64 均需完成真实双账号免登录往返，由评审记录验收结论和脱敏证据。请勿用模拟测试代替签收。
