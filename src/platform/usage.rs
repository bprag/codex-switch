//! Return only the two Codex quota windows for the verified workspace.
use crate::model::{Usage, UsageWindow};
use serde_json::Value;
use switch_core::{Fault, Result};

#[cfg(target_os = "macos")]
pub(crate) fn read_usage(
    home: &std::path::Path,
    expected: switch_core::Identity,
    cli: &super::VerifiedCli,
    cancelled: &crate::profiles::Cancelled,
) -> Result<(Usage, super::Diagnostic)> {
    use super::{CliLogin, app_server, codex::checked_file_login};
    app_server::run_command(
        app_server::Scope::Login(home),
        cli.command(),
        cancelled,
        move |server| {
            let verify = |server: &mut app_server::Server| {
                let login = checked_file_login(server)?;
                if login.current.is_none() {
                    return Err(Fault::LoginNotFound);
                }
                if login.login(&expected) != CliLogin::Current {
                    return Err(Fault::IdentityMismatch);
                }
                Ok(login)
            };
            verify(server)?;
            let reply = server.call(
                "account/rateLimits/read",
                serde_json::json!({"excludeResetCreditDetails":true}),
            )?;
            let login = verify(server)?;
            Ok((parse(&reply, &expected.workspace)?, login))
        },
    )
}

fn parse(reply: &Value, workspace: &str) -> Result<Usage> {
    if !reply["accountId"].is_null() && reply["accountId"] != workspace {
        return Err(Fault::IdentityMismatch);
    }
    let limits = reply["rateLimitsByLimitId"]
        .get("codex")
        .unwrap_or(&reply["rateLimits"]);
    if !limits.is_object() || (!limits["limitId"].is_null() && limits["limitId"] != "codex") {
        return Err(Fault::Probe);
    }
    let mut usage = Usage::default();
    for key in ["primary", "secondary"] {
        let window = &limits[key];
        let target = match window["windowDurationMins"].as_i64() {
            Some(300) => &mut usage.five_hours,
            Some(10080) => &mut usage.week,
            _ => continue,
        };
        let Some(percent @ 0..=100) = window["usedPercent"].as_u64() else {
            continue;
        };
        if target.is_some() {
            return Err(Fault::Probe);
        }
        *target = Some(UsageWindow {
            used_percent: percent as u8,
            resets_at: window["resetsAt"].as_i64().filter(|t| *t > 0),
        });
    }
    Ok(usage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chooses_codex_and_uses_durations_instead_of_order() {
        let reply = json!({
            "accountId":"team",
            "rateLimits":{"primary":{"windowDurationMins":300,"usedPercent":99}},
            "rateLimitsByLimitId":{"codex":{
                "primary":{"windowDurationMins":10080,"usedPercent":45,"resetsAt":1900000000},
                "secondary":{"windowDurationMins":300,"usedPercent":0,"resetsAt":null}
            }}
        });
        assert_eq!(parse(&reply, "other"), Err(Fault::IdentityMismatch));
        let usage = parse(&reply, "team").unwrap();
        assert_eq!(
            usage.five_hours,
            Some(UsageWindow {
                used_percent: 0,
                resets_at: None
            })
        );
        assert_eq!(
            usage.week,
            Some(UsageWindow {
                used_percent: 45,
                resets_at: Some(1900000000)
            })
        );
    }

    #[test]
    fn missing_or_incompatible_windows_never_look_unused() {
        let mut reply = json!({"rateLimits":{
            "primary":{"windowDurationMins":300,"usedPercent":100},
            "secondary":{"windowDurationMins":10080,"usedPercent":-1}
        }});
        let usage = parse(&reply, "team").unwrap();
        assert_eq!(usage.five_hours.unwrap().used_percent, 100);
        assert_eq!(usage.week, None);
        reply["rateLimits"]["primary"]["windowDurationMins"] = json!(60);
        assert_eq!(parse(&reply, "team"), Ok(Usage::default()));
        reply["rateLimits"]["limitId"] = json!("review");
        assert_eq!(parse(&reply, "team"), Err(Fault::Probe));
    }
}
