# Codex Switch 架构导览

从 [main.rs](../src/main.rs) 进入应用。它解析参数，持有单实例锁和预览目录，选择清理数据或打开窗口。窗口与托盘共用一个后台工作线程，运行期间由这个线程持有管理器的 SQLite 连接。

## 代码放在哪里

| 要修改的内容 | 入口 | 职责 |
| --- | --- | --- |
| 账号列表、行菜单和窗口 | [ui](../src/ui/mod.rs) | `accounts.rs` 和 `account_actions.rs` 渲染页面，`components.rs` 提供共用控件，`render.rs` 组装窗口 |
| 按钮、快捷键和托盘 | [controller.rs](../src/ui/controller.rs) | `tray.rs` 把菜单 ID 转成事件。控制器处理页面跳转、请求合并和回包 |
| 后台命令与结果 | [service](../src/service/mod.rs) | `Client` 封装通道，`protocol.rs` 定义 `Job`、`Reply`、`Snapshot`，`worker.rs` 按顺序执行命令 |
| 账号、配置标识和查询 | [model.rs](../src/model.rs) | `Account`、`Profile`、`Slot`、`Query` 可在界面、登录解析和持久化之间共享 |
| 独立登录与配置启动 | [profiles](../src/profiles/mod.rs) | `login.rs` 管理登录进程和目录生命周期，`launcher.rs` 管理等待、启动与取消 |
| 平台与 Codex 通信 | [platform](../src/platform/mod.rs) | `process.rs` 管理锁和子进程，`desktop.rs` 识别桌面进程，`app_server.rs` 处理通信，`codex.rs` 核对身份 |
| 数据库与凭据引用 | [store](../src/store/mod.rs) | `accounts.rs` 负责账号读写，`credentials.rs` 协调系统凭据库，`operations.rs` 记录操作进度，`schema.rs` 负责建库、校验和备份 |
| 桌面操作策略 | [switch-core](../crates/switch-core/src/lib.rs) | `desktop.rs` 定义桌面能力，`policy.rs` 决定操作顺序，`error.rs` 定义错误及提示 |

## 一次操作如何完成

1. 界面将用户动作转换成命令。前台命令携带当时的查询参数。查询进行中再次搜索会标记待刷新，当前请求结束后取最新条件。
2. 后台线程串行处理请求，返回列表、托盘账号和操作状态。窗口只在登录或启动进行时发送轮询。后台完成通知与前台命令回执分别处理。
3. 新增账号时，登录进程使用独立目录。进程成功退出后，由新的 Codex 进程读回用户和工作区。账号事务提交后才保留目录。取消或失败时释放本次登录占用的资源。
4. 打开配置时，`profiles::Host` 提供进程观察、配置检查、正常退出和启动。切换前检查目标登录并记录操作意图，向同一已核验的实例请求正常退出。后台轮询确认进程退出后，由 `profiles/selection.rs` 在文件锁保护下切换当前登录。启动前后由 `profiles/reuse.rs` 比对目标登录文件和共用 `config.toml` 的元数据，在相关文件未变且 CLI 监测仍有效时复用核验结果。检测到变化或无法复用时重新调用 CLI。启动后仍核对回执、共用数据库和唯一桌面锁。中断恢复不会重放外部动作。

## 模块边界

- 界面和测试通过 `service::Client` 提交命令。账号、配置标识和查询类型统一从 `model` 引入。
- 配置启动适配器在 [mac.rs](../src/profiles/mac.rs) 和 [windows.rs](../src/profiles/windows.rs)。托盘和主窗口共用切换流程。托盘切换保留当前页面和窗口显隐状态，失败原因留在管理器中供查看。CLI 身份只用于核对登录，无法证明桌面任务空闲。
- [files.rs](../src/files.rs) 管理文件归属与原子写入，[vault.rs](../src/vault.rs) 管理系统凭据引用。Codex 保管登录令牌。macOS 上的所有账号在启动时均使用 `~/.codex`。登录文件按账号暂存，不读写令牌内容。切换前检查相关文件是否仍被占用。
- [schema.sql](../src/store/schema.sql) 定义管理器的数据库结构。空库在单个事务中初始化。打开已有数据库时，管理器会核对应用标识、格式、建库脚本摘要、完整性及外键。
