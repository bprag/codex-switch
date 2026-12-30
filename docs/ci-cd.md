# CI 与发布

## 从哪里开始

| 场景 | Actions 入口 | 结果 |
| --- | --- | --- |
| 提交 PR、进入合并队列或推送到 `main` | [CI](../.github/workflows/ci.yml) | `CI gate` 汇总本次检查 |
| 在普通分支提前验证代码 | CI → Run workflow | 双平台检查和依赖审计 |
| 排查依赖或许可证 | [Dependency Audit](../.github/workflows/dependency-audit.yml) → Run workflow | RustSec 公告、许可证、来源和版本检查 |
| 验证候选发布包 | [Release](../.github/workflows/release.yml) → Run workflow | `Preview` 运行生成 DMG 和 ZIP |
| 发布 Beta 或正式版 | 推送 `v*` 标签 | `Publish` 运行创建 GitHub Release |

分支保护只需将 `CI gate` 设为必需检查。它会核对本次变更需要运行的所有任务。

## 每次跑哪些检查

所有 CI 先执行 actionlint、ShellCheck、触发规则测试和 rustfmt。下表列出通过后并行执行的任务。一个 PR 同时命中多条规则时，取所有需要执行的任务。

| 变更或触发方式 | 双平台 Clippy 和测试 | 依赖审计 | 双平台打包 |
| --- | :---: | :---: | :---: |
| PR 只改根目录 Markdown 或 `docs/` | — | — | — |
| PR 修改一般源代码 | ✓ | — | — |
| PR 修改任意 Cargo.toml、根 Cargo.lock、.cargo/ 或 deny.toml | ✓ | ✓ | — |
| PR 修改 build.rs、packaging/、assets/icons/ 或 crates/xtask/ | ✓ | — | ✓ |
| PR 修改 CI 或 Release 工作流、.github/actions/ 或 .github/scripts/ | ✓ | ✓ | ✓ |
| PR 修改其他 .github/ 文件 | ✓ | ✓ | — |
| 合并队列、推送到 main、手动运行 CI | ✓ | ✓ | — |
| Release 演练或推送版本标签 | ✓ | ✓ | ✓ |

PR 比较合并提交与其第一父提交。重命名同时检查新旧路径，无法取得差异时检查失败。同一 PR 或 main 的新提交会取消旧的自动检查，手动重跑旧提交不会取消最新一轮。只有 main 的推送检查会保存 Rust 缓存。打包使用独立的干净环境。

`CI gate` 对照计划和实际结果。只有计划外的任务可以跳过。计划内任务失败、取消或跳过，都会导致检查失败。依赖审计还会在每周一 02:17 UTC 独立运行。

## 如何读一次运行

- **工作流**按用途命名。运行标题显示 PR 编号和标题，或区分 `Preview v1.0.0-beta.2 from main` 和 `Publish v1.0.0-beta.2`。
- **任务**写明动作、产物和平台，例如 `Test (macOS arm64)` 和 `Package ZIP (Windows x64)`。两个平台各自跑完，便于同时排查。
- **产物**使用发布文件名直接上传，下载后无需解开外层压缩包。PR #42 的 Windows 产物为 `Codex-Switch-1.0.0-pr.42-x64.zip`，保留 3 天。演练和标签构建产物保留 14 天。PR 发布包来自待审代码，仅供隔离环境测试。

## 发布边界

1. Release 调用 `cargo xtask check-release`。Beta 序号、工作区版本和正式版双平台签收规则见[打包与发布](../CONTRIBUTING.md#打包与发布)。
2. Release 调用同一个 CI，传入已验证的版本。测试和打包共用平台清单，分别在 macOS arm64 和 Windows x64 运行。
3. 演练与发布都下载本次运行的两个发布包，检查平台、文件名和非空结果，并验证 Windows ZIP 完整且根目录仅含非空的 `codex-switch.exe`。演练到此结束。推标签会独立重建，既不复用 PR 附件，也不复用演练附件。
4. 只有 `Publish GitHub Release` 可写入仓库。发布前再次解析远端标签，若提交已改变则终止。Beta 标为 Pre-release，正式版继续要求真实双账号验收。两者均只上传 DMG 和 ZIP。

## 维护约定

- Rust 版本集中在 [setup-rust](../.github/actions/setup-rust/action.yml)。测试和打包的运行器、架构与文件后缀集中在 CI 的 `&platforms`。
- 改动[路径规则](../.github/scripts/plan-ci.sh)时补充[回归用例](../.github/scripts/test-plan-ci.sh)。新增检查时同步更新 `gate.needs` 和汇总步骤。
- 外部 Action 固定到提交，Dependabot 每周汇总更新。升级 actionlint 时同步更新 CI 中 Linux 压缩包的校验值。
