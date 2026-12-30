//! Read-only capability probe. A separate App Server cannot establish
//! desktop idleness, even when all of its local queues are empty.
#[cfg(target_os = "macos")]
use crate::platform::app_server::{self, Scope, Server};
use serde_json::{Value, json};
use switch_core::{Fault, Result};

fn identifier(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.is_empty())
}

fn account_summary(account: &Value, saved: &Value) -> Result<Value> {
    let sessions = saved["sessions"].as_array().ok_or(Fault::Probe)?;
    let mut active = sessions.iter().filter(|r| r["isActive"] == true);
    let row = match (active.next(), active.next()) {
        (Some(row), None) => row,
        _ => &Value::Null,
    };
    Ok(json!({
        "chatgpt":account["account"]["type"]=="chatgpt",
        "saved_count":sessions.len(),
        "switch_flag_present":saved.get("supportsChatgptAccountSwitching").is_some(),
        "switch_flag_true":saved["supportsChatgptAccountSwitching"]==true,
        "one_active_matching_session":identifier(&saved["activeSessionId"]).is_some_and(|s|row["sessionId"]==s),
        "user_id_matches":identifier(&account["userId"]).is_some_and(|s|row["userId"]==s),
        "selected_workspace_listed":identifier(&row["selectedWorkspaceAccountId"]).is_some_and(|s|
            row["workspaces"].as_array().is_some_and(|list| list.iter().any(|w|w["accountId"]==s))),
    }))
}

fn work_state(status: &Value, terminals: &Value, queue: &Value) -> &'static str {
    if status["type"] == "active"
        || [terminals, queue]
            .iter()
            .any(|p| p["data"].as_array().is_some_and(|rows| !rows.is_empty()))
    {
        "busy"
    } else {
        "unknown"
    }
}

#[cfg(target_os = "macos")]
fn data(page: &Value) -> Result<&[Value]> {
    page["data"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or(Fault::Probe)
}

#[cfg(target_os = "macos")]
fn sample(server: &mut Server, ephemeral: bool) -> Result<Value> {
    let started = server.call(
        "thread/start",
        json!({"ephemeral":ephemeral,"sandbox":"read-only"}),
    )?;
    let id = identifier(&started["thread"]["id"]).ok_or(Fault::Probe)?;
    let thread = server.call("thread/read", json!({"threadId":id,"includeTurns":false}))?;
    let status = &thread["thread"]["status"];
    let params = json!({"threadId":id,"limit":1});
    let terminals = server.call("thread/backgroundTerminals/list", params.clone())?;
    let loaded = server.call("thread/loaded/list", json!({}))?;
    let mut report = json!({
        "loaded":data(&loaded)?.iter().any(|s|s==id),
        "idle":status["type"]=="idle",
        "terminals_empty":data(&terminals)?.is_empty() && terminals["nextCursor"].is_null(),
    });
    let queue = match server.request("thread/queue/list", params)? {
        Ok(queue) => {
            report["queue_empty"] =
                json!(data(&queue)?.is_empty() && queue["nextCursor"].is_null());
            queue
        }
        Err(-32600) if ephemeral => {
            report["queue_error_code"] = json!(-32600);
            Value::Null
        }
        Err(_) => return Err(Fault::Probe),
    };
    report["work_state"] = json!(work_state(status, &terminals, &queue));
    Ok(report)
}

#[test]
#[ignore = "requires the signed Codex CLI on macOS"]
#[cfg(target_os = "macos")]
fn isolated_app_server() {
    let temp = tempfile::tempdir().unwrap();
    app_server::run(Scope::Isolated(temp.path()), |server| {
        let (account, saved) = server.login()?;
        account_summary(&account, &saved)?;
        sample(server, false)?;
        sample(server, true)?;
        Ok(())
    })
    .unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Value, Value) {
        (
            json!({"account":{"type":"chatgpt"},"userId":"user-A"}),
            json!({"activeSessionId":"login-A","sessions":[{"isActive":true,"userId":"user-A",
           "sessionId":"login-A","selectedWorkspaceAccountId":"workspace-X",
           "workspaces":[{"accountId":"workspace-X"}]}]}),
        )
    }

    #[test]
    fn output_excludes_identifiers() {
        let (account, saved) = fixture();
        let report = account_summary(&account, &saved).unwrap();
        assert!(
            report
                .as_object()
                .unwrap()
                .values()
                .all(|v| v.is_boolean() || v.is_u64())
        );
        for field in [
            "one_active_matching_session",
            "user_id_matches",
            "selected_workspace_listed",
        ] {
            assert_eq!(report[field], true);
        }
    }

    #[test]
    fn switching_requires_explicit_boolean() {
        let (account, mut saved) = fixture();
        assert_eq!(
            account_summary(&account, &saved).unwrap()["switch_flag_present"],
            false
        );
        for flag in [
            json!(false),
            Value::Null,
            json!(1),
            json!("true"),
            json!(true),
        ] {
            saved["supportsChatgptAccountSwitching"] = flag.clone();
            assert_eq!(
                account_summary(&account, &saved).unwrap()["switch_flag_true"],
                flag == true
            );
        }
    }

    #[test]
    fn mismatched_user_and_workspace() {
        let (account, mut saved) = fixture();
        saved["sessions"][0]["selectedWorkspaceAccountId"] = json!("user-A");
        saved["sessions"][0]["userId"] = json!("user-B");
        let report = account_summary(&account, &saved).unwrap();
        assert_eq!(report["user_id_matches"], false);
        assert_eq!(report["selected_workspace_listed"], false);
    }

    #[test]
    fn ambiguous_active_session() {
        let (account, mut saved) = fixture();
        saved["sessions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"sessionId":"login-B","isActive":true}));
        assert_eq!(
            account_summary(&account, &saved).unwrap()["one_active_matching_session"],
            false
        );
    }

    #[test]
    fn active_blocks_with_or_without_flags() {
        for flags in [
            json!([]),
            json!(["waitingOnApproval"]),
            json!(["waitingOnUserInput"]),
        ] {
            assert_eq!(
                work_state(
                    &json!({"type":"active","activeFlags":flags}),
                    &Value::Null,
                    &Value::Null
                ),
                "busy"
            );
        }
    }

    #[test]
    fn terminals_and_queues_block() {
        let busy = json!({"data":[{}]});
        for (a, b) in [(&Value::Null, &busy), (&busy, &Value::Null)] {
            assert_eq!(work_state(&json!({"type":"idle"}), a, b), "busy");
        }
    }

    #[test]
    fn incomplete_or_empty_evidence_never_grants_idle() {
        let empty = json!({"data":[]});
        for state in ["idle", "notLoaded", "systemError", "unexpected"] {
            for page in [
                &empty,
                &Value::Null,
                &json!({"data":[],"nextCursor":"more"}),
            ] {
                assert_eq!(work_state(&json!({"type":state}), &empty, page), "unknown");
            }
        }
    }
}
