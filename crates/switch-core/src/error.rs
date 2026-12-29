#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Unsupported,
    ForeignInstance,
    TaskBusy,
    TaskUnknown,
    MissingIdentity,
    IdentityMismatch,
    Revoked,
    ReauthRequired,
    QuitTimeout,
    LaunchTimeout,
    VerifyTimeout,
    Uncalibrated,
    Vault,
    Store,
    StoreFormat,
    InProgress,
    Duplicate,
    BadInput,
    Probe,
    ProfileDirectory,
    LoginStorage,
    LoginBusy,
    ProfileMismatch,
    LaunchFailed,
    DesktopChanged,
    QuitRejected,
    SwitchCancelled,
    NotBound,
    LoginNotFound,
    LoginFailed,
    Cleanup,
}

impl Fault {
    pub fn message(self) -> &'static str {
        match self {
            Self::Unsupported => "该版本未验证桌面端跨账号选择与回读，已阻止自动操作。",
            Self::ForeignInstance => {
                "检测到未归属的 Codex 实例。请确认工作已保存，手动退出客户端后重试。"
            }
            Self::TaskBusy => "Codex 仍有任务在执行，请等待任务结束。",
            Self::TaskUnknown => "无法确认桌面任务状态。请先检查任务并手动退出 Codex，再重试。",
            Self::MissingIdentity => "缺少已核验的用户或工作区，不能自动选择此账号。",
            Self::IdentityMismatch => "实际身份或工作区与目标不符，已停止操作。请重试。",
            Self::Revoked => "官方已确认此账号授权失效，请单独重新认证。",
            Self::ReauthRequired => "官方要求此账号重新验证，请主动发起认证。",
            Self::QuitTimeout => "尚未确认客户端退出，已取消后续启动。",
            Self::LaunchTimeout => "客户端启动超时，请重试。",
            Self::VerifyTimeout => "身份核验超时，请重试。",
            Self::Uncalibrated => "此版本尚无经过验证的超时配置。",
            Self::Vault => "系统凭据库不可用，请解锁后重试。",
            Self::Store => "本地数据无法安全读写，请检查磁盘空间、文件权限及版本。",
            Self::StoreFormat => "无法识别管理器数据库格式，已停止加载。请保留数据目录中的文件。",
            Self::InProgress => "另一个操作尚未结束，请稍后重试。",
            Self::Duplicate => "该账号已在列表中，原有记录保持不变。",
            Self::BadInput => "请检查输入内容和长度。",
            Self::Probe => "无法读取本机登录信息。请检查官方客户端及其内置 CLI 后重试。",
            Self::LoginStorage => {
                "无法安全切换本机登录。请检查文件权限、登录存储方式和配置目录，保留现有文件。"
            }
            Self::LoginBusy => "其他程序仍在使用 Codex 数据或登录文件，请等待操作完成后重试。",
            Self::ProfileDirectory => {
                "配置目录缺失、路径过长或权限异常。已停止操作，未重建或覆盖原目录。"
            }
            Self::ProfileMismatch => "无法确认桌面端使用了目标配置。请打开 Codex 并检查当前窗口。",
            Self::LaunchFailed => {
                "无法打开官方 ChatGPT。请检查应用程序目录中的 ChatGPT.app 和签名。"
            }
            Self::DesktopChanged => {
                "无法确认唯一的 ChatGPT 实例，或进程已变化。已停止切换，请稍后重试。"
            }
            Self::QuitRejected => "ChatGPT 未接受退出请求，已停止切换。",
            Self::SwitchCancelled => "已停止等待切换。",
            Self::NotBound => "这条资料尚未关联配置，请通过 Codex 登录。",
            Self::LoginFailed => "Codex 登录未完成或已超时，请重新添加账号。",
            Self::LoginNotFound => {
                "未能匹配这套配置已保存的登录。请检查配置，或在「…」菜单选择「打开并登录」。"
            }
            Self::Cleanup => "部分文件无法确认归属或正在使用。请退出管理器后按卸载说明重试。",
        }
    }
}

pub type Result<T> = std::result::Result<T, Fault>;
