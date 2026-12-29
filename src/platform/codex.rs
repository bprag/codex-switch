//! Validate the active session and workspace before exposing account metadata.
#[cfg(target_os = "macos")]
use super::app_server;
use crate::model::Profile;
#[cfg(any(target_os = "macos", test))]
use serde_json::Value;
use switch_core::Identity;
#[cfg(any(target_os = "macos", test))]
use switch_core::{Fault, Result};

#[derive(Clone)]
pub struct Diagnostic {
    pub saved: usize,
    pub switching: Option<bool>,
    pub current: Option<Profile>,
    inactive: Vec<Identity>,
    other_provider: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliLogin {
    Current,
    Saved,
    OtherWorkspace,
    OtherUser,
    OtherProvider,
    SignedOut,
    Incomplete,
}

impl Diagnostic {
    pub fn login(&self, identity: &Identity) -> CliLogin {
        if !identity.complete() {
            return CliLogin::Incomplete;
        }
        if let Some(current) = &self.current {
            if !current.identity.complete() {
                return CliLogin::Incomplete;
            }
            if &current.identity == identity {
                return CliLogin::Current;
            }
            if current.identity.subject == identity.subject {
                return CliLogin::OtherWorkspace;
            }
        }
        if self.inactive.contains(identity) {
            CliLogin::Saved
        } else if self.current.is_some() {
            CliLogin::OtherUser
        } else if self.other_provider {
            CliLogin::OtherProvider
        } else {
            CliLogin::SignedOut
        }
    }
}

#[cfg(any(target_os = "macos", test))]
fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().trim().to_owned()
}

#[cfg(any(target_os = "macos", test))]
fn selected_identity(row: &Value) -> Option<Identity> {
    let subject = text(&row["userId"]);
    let workspace = text(&row["selectedWorkspaceAccountId"]);
    if workspace.is_empty() || text(&row["sessionId"]).is_empty() {
        return None;
    }
    let mut matching = row["workspaces"]
        .as_array()?
        .iter()
        .filter(|w| text(&w["accountId"]) == workspace);
    let w = matching.next()?;
    if matching.next().is_some()
        || w.get("isDeactivated").is_some_and(|v| v != false)
        || !(w["canAccessWithSession"].is_null() || w["canAccessWithSession"] == true)
    {
        return None;
    }
    Some(Identity { subject, workspace })
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn parse(account: &Value, saved: &Value) -> Result<Diagnostic> {
    let rows = saved["sessions"].as_array().ok_or(Fault::Probe)?;
    let mut seen = std::collections::HashSet::new();
    for row in rows {
        let id = text(&row["sessionId"]);
        if !row["isActive"].is_boolean() || id.is_empty() || !seen.insert(id) {
            return Err(Fault::Probe);
        }
    }
    let mut result = Diagnostic {
        saved: rows.len(),
        switching: saved["supportsChatgptAccountSwitching"].as_bool(),
        current: None,
        inactive: rows
            .iter()
            .filter(|r| r["isActive"] == false)
            .filter_map(selected_identity)
            .filter(Identity::complete)
            .collect(),
        other_provider: false,
    };
    let mut active = rows.iter().filter(|row| row["isActive"] == true);
    let Some(user) = account.get("account") else {
        return Err(Fault::Probe);
    };
    if user["type"] != "chatgpt" {
        if !user.is_null() {
            if !matches!(
                user["type"].as_str(),
                Some("apiKey" | "amazonBedrock" | "gcp")
            ) {
                return Err(Fault::Probe);
            }
            result.other_provider = true;
        } else if active.next().is_some() || !saved["activeSessionId"].is_null() {
            return Err(Fault::IdentityMismatch);
        }
        return Ok(result);
    }
    let row = active.next().ok_or(Fault::IdentityMismatch)?;
    let identity = selected_identity(row).ok_or(Fault::IdentityMismatch)?;
    let email = text(&user["email"]);
    let routing = &account["workspaceRouting"];
    if active.next().is_some()
        || row["sessionId"] != saved["activeSessionId"]
        || identity.subject != text(&account["userId"])
        || (!routing.is_null() && text(&routing["chatgptAccountId"]) != identity.workspace)
        || (identity.subject.is_empty()
            && (email.is_empty() || !text(&row["email"]).eq_ignore_ascii_case(&email)))
    {
        return Err(Fault::IdentityMismatch);
    }
    result.current = Some(Profile {
        identity,
        email,
        nickname: text(&row["displayName"]),
        plan: text(&user["planType"]),
    });
    Ok(result)
}

/// Independent diagnostic process, never a desktop bridge. Only project
/// selected display fields out of the response. Do not log serde or I/O errors.
#[cfg(target_os = "macos")]
pub(crate) fn diagnose_file_login(
    home: &std::path::Path,
    cli: &super::VerifiedCli,
    cancelled: &crate::profiles::Cancelled,
) -> Result<Diagnostic> {
    app_server::run_command(
        app_server::Scope::Login(home),
        cli.command(),
        cancelled,
        checked_file_login,
    )
}

#[cfg(target_os = "macos")]
pub(super) fn checked_file_login(server: &mut app_server::Server) -> Result<Diagnostic> {
    let settings = server.call(
        "config/read",
        serde_json::json!({"includeLayers":false, "excludeOrigins":true}),
    )?;
    let config = settings["config"].as_object().ok_or(Fault::Probe)?;
    if config
        .get("cli_auth_credentials_store")
        .is_some_and(|mode| !mode.is_null() && mode != "file")
    {
        return Err(Fault::LoginStorage);
    }
    let (account, saved) = server.login()?;
    let diagnostic = parse(&account, &saved)?;
    if diagnostic.other_provider || diagnostic.saved > 1 {
        return Err(Fault::LoginStorage);
    }
    Ok(diagnostic)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn capability_does_not_replace_matching_session_user_and_scope() {
        let account = json!({"userId":"a","account":{"type":"chatgpt","email":"a@example.com","planType":"team"}});
        let mut saved = json!({"activeSessionId":"s","sessions":[{"sessionId":"s","userId":"a","isActive":true,
            "workspaces":[{"accountId":"p"}],"selectedWorkspaceAccountId":"p"}]});
        assert_eq!(parse(&account, &saved).unwrap().switching, None);
        saved["supportsChatgptAccountSwitching"] = json!(true);
        for (key, value) in [
            ("userId", "b"),
            ("sessionId", "bad"),
            ("selectedWorkspaceAccountId", "work"),
        ] {
            let mut mismatch = saved.clone();
            mismatch["sessions"][0][key] = json!(value);
            assert!(matches!(
                parse(&account, &mismatch),
                Err(Fault::IdentityMismatch)
            ));
        }
        saved["sessions"][0]["workspaces"][0]["isDeactivated"] = json!(true);
        assert!(parse(&account, &saved).is_err());
    }

    fn identity(subject: &str, workspace: &str) -> Identity {
        Identity {
            subject: subject.into(),
            workspace: workspace.into(),
        }
    }

    #[test]
    fn status_matches_subject_and_selected_workspace_without_email_shortcuts() {
        let mut account = json!({"userId":"a", "account":{"type":"chatgpt","email":"same@example.com"},
            "workspaceRouting":{"chatgptAccountId":"team"}});
        let mut saved = json!({"activeSessionId":"s","sessions":[
            {"sessionId":"s","isActive":true,"userId":"a","email":"same@example.com",
             "selectedWorkspaceAccountId":"team","workspaces":[{"accountId":"personal"},{"accountId":"team"}]},
            {"sessionId":"other","isActive":false,"userId":"b","email":"same@example.com",
             "selectedWorkspaceAccountId":"team","workspaces":[{"accountId":"team"}]}
        ]});
        let probe = parse(&account, &saved).unwrap();
        assert_eq!(probe.login(&identity("a", "team")), CliLogin::Current);
        assert_eq!(
            probe.login(&identity("a", "personal")),
            CliLogin::OtherWorkspace
        );
        assert_eq!(probe.login(&identity("b", "team")), CliLogin::Saved);
        assert_eq!(probe.login(&identity("c", "team")), CliLogin::OtherUser);
        assert_eq!(probe.login(&identity("", "team")), CliLogin::Incomplete);
        account["workspaceRouting"]["chatgptAccountId"] = json!("personal");
        assert!(matches!(
            parse(&account, &saved),
            Err(Fault::IdentityMismatch)
        ));
        account["workspaceRouting"] = Value::Null;
        saved["sessions"][1]["isActive"] = json!(true);
        assert!(matches!(
            parse(&account, &saved),
            Err(Fault::IdentityMismatch)
        ));
        saved["sessions"][1]["isActive"] = json!(false);
        saved["sessions"][0]["workspaces"][1]["canAccessWithSession"] = json!(false);
        assert!(matches!(
            parse(&account, &saved),
            Err(Fault::IdentityMismatch)
        ));
    }

    #[test]
    fn incomplete_and_missing_login_are_distinct_from_bad_responses() {
        let id = identity("a", "team");
        let empty = json!({"sessions":[]});
        assert_eq!(
            parse(&json!({"account":null}), &empty).unwrap().login(&id),
            CliLogin::SignedOut
        );
        assert_eq!(
            parse(&json!({"account":{"type":"apiKey"}}), &empty)
                .unwrap()
                .login(&id),
            CliLogin::OtherProvider
        );
        assert!(parse(&json!({}), &empty).is_err());
        let saved = json!({"activeSessionId":"s","sessions":[{"isActive":true,
            "sessionId":"s","email":"same@example.com","selectedWorkspaceAccountId":"team",
            "workspaces":[{"accountId":"team"}]}]});
        assert!(parse(&json!({"account":null}), &saved).is_err());
        let account = json!({"account":{"type":"chatgpt","email":"same@example.com"}});
        assert_eq!(
            parse(&account, &saved).unwrap().login(&id),
            CliLogin::Incomplete
        );
    }
}
