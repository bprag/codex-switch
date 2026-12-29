use std::time::{Duration, Instant};
use switch_core::*;

fn user(s: &str) -> Identity {
    Identity {
        subject: s.into(),
        workspace: "personal".into(),
    }
}
fn instance(s: &str) -> Instance {
    Instance {
        generation: 1,
        identity: user(s),
    }
}
fn limits() -> Limits {
    let period = Duration::from_secs(1);
    Limits {
        quit: period,
        launch: period,
        verify: period,
    }
}

#[derive(Default)]
struct Fake {
    current: Option<Instance>,
    guard: Option<Fault>,
    target_error: Option<Fault>,
    wrong: Option<Instance>,
    race: bool,
    events: Vec<&'static str>,
}

impl Desktop for Fake {
    type Permit = u64;
    fn inspect(&mut self) -> Result<Presence> {
        Ok(self
            .current
            .clone()
            .map(Presence::Owned)
            .unwrap_or(Presence::Absent))
    }
    fn preflight(&mut self, _: &Identity) -> Result<()> {
        self.events.push("check");
        self.target_error.map_or(Ok(()), Err)
    }
    fn retained(&mut self, _: &Identity) -> Result<()> {
        self.events.push("retain");
        Ok(())
    }
    fn work(&mut self, app: &Instance) -> Work<u64> {
        self.events.push("guard");
        match self.guard {
            Some(Fault::TaskBusy) => Work::Busy,
            Some(_) => Work::Unknown,
            None => Work::Idle(app.generation),
        }
    }
    fn quit_if_idle(&mut self, permit: u64, _: Instant) -> Result<()> {
        if self.race || self.current.as_ref().map(|i| i.generation) != Some(permit) {
            return Err(Fault::TaskBusy);
        }
        self.events.push("quit");
        self.current = None;
        Ok(())
    }
    fn launch_silent(&mut self, target: &Identity, _: Instant) -> Result<u64> {
        assert!(self.current.is_none());
        self.current = Some(Instance {
            identity: target.clone(),
            generation: 7,
        });
        self.events.push("silent");
        Ok(7)
    }
    fn verify(&mut self, _: u64, _: Instant) -> Result<Instance> {
        self.events.push("verify");
        self.wrong
            .clone()
            .or_else(|| self.current.clone())
            .ok_or(Fault::IdentityMismatch)
    }
    fn authorize(&mut self, target: Option<&Identity>) -> Result<Identity> {
        self.events.push("login");
        Ok(target.cloned().unwrap_or(user("b")))
    }
    fn focus(&mut self, _: &Instance) -> Result<()> {
        self.events.push("focus");
        Ok(())
    }
}

fn from_a() -> Fake {
    Fake {
        current: Some(instance("a")),
        ..Default::default()
    }
}
fn select(fake: &mut Fake, s: &str) -> Result<Outcome> {
    execute(fake, Action::Switch, Some(&user(s)), Some(limits()), |_| {
        Ok(())
    })
}

#[test]
fn cold_hot_focus_and_visibility() {
    let mut f = Fake::default();
    for name in ["a", "b", "a"] {
        let outcome = select(&mut f, name).unwrap();
        assert!(matches!(outcome, Outcome::Switched));
        assert!(outcome.hide_window(true));
        assert!(!outcome.hide_window(false));
        assert!(f.current.as_ref().unwrap().identity == user(name));
    }
    assert!(!f.events.contains(&"login"));
    assert_eq!(f.events.iter().filter(|e| **e == "quit").count(), 2);
    f.events.clear();
    assert!(matches!(select(&mut f, "a"), Ok(Outcome::Focused)));
    assert_eq!(f.events, ["focus"]);
}

#[test]
fn invalid_destination_never_closes_source() {
    for fault in [
        Fault::Revoked,
        Fault::ReauthRequired,
        Fault::Vault,
        Fault::Unsupported,
    ] {
        let mut f = from_a();
        f.target_error = Some(fault);
        assert_eq!(select(&mut f, "b").err(), Some(fault));
        assert_eq!(f.events, ["check"]);
    }
}

#[test]
fn busy_unknown_and_new_task_block_every_disruptive_action() {
    let b = user("b");
    for (action, target) in [
        (Action::Switch, Some(&b)),
        (Action::Add, None),
        (Action::Close, None),
        (Action::Reauthorize, Some(&b)),
    ] {
        for guard in [Some(Fault::TaskBusy), Some(Fault::TaskUnknown), None] {
            let mut f = from_a();
            f.guard = guard;
            f.race = true;
            assert_eq!(
                execute(&mut f, action, target, Some(limits()), |_| Ok(())).err(),
                Some(guard.unwrap_or(Fault::TaskBusy))
            );
            assert!(f.current.is_some());
            assert!(
                f.events
                    .iter()
                    .all(|e| matches!(*e, "retain" | "check" | "guard"))
            );
        }
    }
}

#[test]
fn mismatched_user_workspace_or_receipt_never_commits() {
    for (name, scope, receipt) in [
        ("a", "personal", 7),
        ("b", "other", 7),
        ("b", "personal", 1),
    ] {
        let mut f = from_a();
        f.wrong = Some(Instance {
            generation: receipt,
            identity: Identity {
                subject: name.into(),
                workspace: scope.into(),
            },
        });
        assert_eq!(select(&mut f, "b").err(), Some(Fault::IdentityMismatch));
        assert_eq!(
            f.events,
            [
                "check", "retain", "guard", "quit", "retain", "check", "silent", "verify"
            ]
        );
    }
}

#[test]
fn write_ahead_failure_stops_at_corresponding_boundary() {
    for stop in [
        Phase::Prepare,
        Phase::Guard,
        Phase::QuitIntent,
        Phase::SourceClosed,
        Phase::LaunchIntent,
        Phase::Verify,
    ] {
        let mut f = from_a();
        let result = execute(
            &mut f,
            Action::Switch,
            Some(&user("b")),
            Some(limits()),
            |stage| {
                if stage == stop {
                    Err(Fault::Store)
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(result.err(), Some(Fault::Store));
        assert!(!f.events.contains(&"verify"));
        assert_eq!(f.events.contains(&"silent"), stop == Phase::Verify);
        assert_eq!(
            f.events.contains(&"quit"),
            matches!(
                stop,
                Phase::SourceClosed | Phase::LaunchIntent | Phase::Verify
            )
        );
    }
}

#[test]
fn deadlines_do_not_turn_into_reauthentication_or_fallback() {
    for error in [
        Fault::QuitTimeout,
        Fault::LaunchTimeout,
        Fault::VerifyTimeout,
    ] {
        let mut f = from_a();
        let mut l = limits();
        match error {
            Fault::QuitTimeout => l.quit = Duration::ZERO,
            Fault::LaunchTimeout => l.launch = Duration::ZERO,
            _ => l.verify = Duration::ZERO,
        }
        assert_eq!(
            execute(
                &mut f,
                Action::Switch,
                Some(&user("b")),
                Some(l),
                |_| Ok(())
            )
            .err(),
            Some(error)
        );
        assert!(!f.events.contains(&"login"));
        if error == Fault::QuitTimeout {
            assert!(!f.events.contains(&"silent"));
        }
    }
}

#[test]
fn weak_id_and_missing_baseline_never_launch() {
    let mut f = from_a();
    assert_eq!(select(&mut f, "").err(), Some(Fault::MissingIdentity));
    assert_eq!(
        execute(&mut f, Action::Switch, Some(&user("b")), None, |_| Ok(())).err(),
        Some(Fault::Uncalibrated)
    );
    assert!(!f.events.contains(&"quit"));
}

#[test]
fn close_never_launches_and_add_never_selects() {
    let mut f = from_a();
    assert!(matches!(
        execute(&mut f, Action::Close, None, Some(limits()), |_| Ok(())),
        Ok(Outcome::Closed)
    ));
    assert_eq!(f.events, ["retain", "guard", "quit", "retain"]);
    f.events.clear();
    assert!(matches!(
        execute(&mut f, Action::Add, None, Some(limits()), |_| Ok(())),
        Ok(Outcome::Authorized(_))
    ));
    assert_eq!(f.events, ["login"]);
}
