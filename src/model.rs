//! Shared account data. These types are independent of SQLite, GPUI and the OS.
use switch_core::{Fault, Identity, Result};
use uuid::Uuid;

pub const PAGE: usize = 8;
pub const USAGE_VALIDITY: std::time::Duration = std::time::Duration::from_secs(300);

#[derive(Default, Clone)]
pub struct Query {
    pub search: String,
    pub page: usize,
}

#[derive(Clone)]
pub struct Profile {
    pub identity: Identity,
    pub email: String,
    pub nickname: String,
    pub plan: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UsageWindow {
    pub used_percent: u8,
    /// Unix time in seconds, if supplied by the provider.
    pub resets_at: Option<i64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub five_hours: Option<UsageWindow>,
    pub week: Option<UsageWindow>,
}

#[derive(Clone)]
pub struct Account {
    pub id: String,
    pub(crate) identity: Identity,
    pub slot: Option<Slot>,
    pub opened: Option<i64>,
    pub email: String,
    pub nickname: String,
    pub remark: String,
    pub plan: String,
    pub auth: usize,
    pub created: i64,
    pub last_used: Option<i64>,
    pub error: Option<String>,
}

impl Account {
    pub fn bound(&self) -> bool {
        self.identity.complete()
    }

    pub fn name(&self) -> String {
        self.display_name().to_owned()
    }

    pub fn display_name(&self) -> &str {
        [self.remark.as_str(), &self.nickname, &self.email]
            .into_iter()
            .find(|v| !v.is_empty())
            .unwrap_or("未命名账号")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Slot {
    #[default]
    Default,
    Private(Uuid),
}

impl Slot {
    pub fn key(self) -> String {
        match self {
            Self::Default => "default".into(),
            Self::Private(id) => id.to_string(),
        }
    }

    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "default" => Ok(Self::Default),
            _ => Uuid::parse_str(raw)
                .ok()
                .filter(|id| id.to_string() == raw && !id.is_nil())
                .map(Self::Private)
                .ok_or(Fault::Store),
        }
    }

    pub fn location(self) -> String {
        match self {
            Self::Default => "~/Library/Application Support/Codex".into(),
            Self::Private(id) => format!("~/.codex-switch/{}/data", folder(id)),
        }
    }
}

pub(crate) fn folder(id: Uuid) -> String {
    // Keep CODEX_HOME short enough for macOS Unix socket paths. Never use a display name.
    id.simple().to_string()[16..].to_owned()
}
