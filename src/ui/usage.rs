//! The list caches only the last display values, by stable account id.
use super::{Manager, Page, components::*};
use codex_switch::{
    model::{Account, USAGE_VALIDITY, Usage, UsageWindow},
    service::Job,
};
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Disableable, Icon, Sizable, Theme,
    button::{Button, ButtonVariants},
};
use jiff::Timestamp;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use switch_core::{Fault, Result};

struct Sample {
    fetched: i64,
    result: Result<Usage>,
}

impl Sample {
    fn next_refresh(&self) -> i64 {
        let regular = self.fetched + USAGE_VALIDITY.as_secs() as i64;
        let Ok(usage) = self.result else {
            return regular;
        };
        // Don't repeat a reset if the server briefly returns the old window.
        [usage.five_hours, usage.week]
            .into_iter()
            .flatten()
            .filter_map(|w| w.resets_at)
            .filter(|reset| *reset > self.fetched)
            .fold(regular, i64::min)
    }

    fn due(&self, now: i64) -> bool {
        now < self.fetched || now >= self.next_refresh()
    }
}

#[derive(Default)]
pub(super) struct UsageList {
    samples: HashMap<String, Sample>,
    pending: HashSet<String>,
    queued: HashSet<String>,
    loading: Option<Task<()>>,
    _clock: Option<Task<()>>,
}

impl UsageList {
    pub(super) fn new(cx: &mut Context<Manager>) -> Self {
        let clock = cx.spawn(async move |this, cx| {
            let mut delay = 30;
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(delay))
                    .await;
                let Ok(next) = this.update(cx, |view, cx| {
                    view.refresh_usage(None, cx);
                    if !view.hidden && view.page == Page::Accounts && !view.data.rows.is_empty() {
                        cx.notify();
                    }
                    // Keep countdowns current and wake at the next account's deadline.
                    let now = Timestamp::now().as_second();
                    view.data
                        .rows
                        .iter()
                        .filter_map(|a| view.usage.samples.get(&a.id))
                        .map(|s| s.next_refresh() - now)
                        .filter(|left| *left > 0)
                        .fold(30, i64::min) as u64
                }) else {
                    break;
                };
                delay = next;
            }
        });
        Self {
            _clock: Some(clock),
            ..Self::default()
        }
    }

    pub(super) fn cancel(&mut self) {
        self.loading = None;
        self.pending.clear();
        self.queued.clear();
    }

    fn refreshing(&self, id: &str) -> bool {
        self.pending.contains(id) || self.queued.contains(id)
    }

    fn enqueue(&mut self, id: &str, only: Option<&str>, now: i64) {
        let requested = match only {
            Some(selected) => selected == id,
            None => self.samples.get(id).is_none_or(|s| s.due(now)),
        };
        if requested && !self.refreshing(id) {
            self.queued.insert(id.to_owned());
        }
    }

    pub(super) fn meters(&self, account: &Account, now: i64, t: &Theme) -> Div {
        let unavailable = |reason: &str| {
            label(format!("账号用量 · {reason}"), CAPTION, t.muted_foreground).flex_1()
        };
        let usage = match self.samples.get(&account.id).map(|s| s.result) {
            _ if !eligible(account) => return unavailable("未关联"),
            Some(Ok(usage)) => Some(usage),
            _ if self.refreshing(&account.id) => None,
            Some(Err(Fault::IdentityMismatch)) => return unavailable("账号不匹配"),
            Some(Err(Fault::LoginNotFound)) => return unavailable("需登录"),
            Some(Err(_)) => return unavailable("获取失败"),
            None => None,
        };
        let empty = if usage.is_some() { "未提供" } else { "" };
        let usage = usage.unwrap_or_default();
        row()
            .flex_1()
            .min_w_0()
            .gap_4()
            .items_start()
            .when(show_five_hours(&account.plan), |row| {
                row.child(meter("5 小时用量", usage.five_hours, empty, now, t))
            })
            .child(meter("7 天用量", usage.week, empty, now, t))
    }
}

fn show_five_hours(plan: &str) -> bool {
    !plan.trim().eq_ignore_ascii_case("pro")
}

#[cfg(debug_assertions)]
fn preview_usage(plan: &str, number: u128, now: i64) -> Usage {
    let percent = (number % 101 * 37 % 101) as u8;
    Usage {
        five_hours: show_five_hours(plan).then_some(UsageWindow {
            used_percent: percent,
            resets_at: Some(now + 8100),
        }),
        week: Some(UsageWindow {
            used_percent: 100 - percent,
            resets_at: Some(now + 287000),
        }),
    }
}

fn eligible(account: &Account) -> bool {
    account.slot.is_some() && account.bound()
}

impl Manager {
    fn can_refresh_usage(&self) -> bool {
        self.page == Page::Accounts && !self.busy && !self.data.pending && !self.data.needs_poll()
    }

    pub(super) fn refresh_usage(&mut self, only: Option<&str>, cx: &mut Context<Self>) {
        if !self.can_refresh_usage() {
            return;
        }
        let now = Timestamp::now().as_second();
        let listed: HashSet<_> = self.data.rows.iter().map(|a| a.id.as_str()).collect();
        self.usage
            .samples
            .retain(|id, sample| !sample.due(now) || listed.contains(id.as_str()));
        for account in self.data.rows.iter().filter(|a| eligible(a)) {
            self.usage.enqueue(&account.id, only, now);
        }
        self.start_usage(cx);
    }

    fn start_usage(&mut self, cx: &mut Context<Self>) {
        if self.usage.loading.is_some() || self.usage.queued.is_empty() {
            return;
        }
        let queued = std::mem::take(&mut self.usage.queued);
        if !self.can_refresh_usage() {
            return;
        }
        if self.preview {
            // Synthetic rows only. Never resolve a real login in preview mode.
            #[cfg(debug_assertions)]
            for account in self.data.rows.iter().filter(|a| queued.contains(&a.id)) {
                let now = Timestamp::now().as_second();
                let number = uuid::Uuid::parse_str(&account.id)
                    .expect("synthetic account id")
                    .as_u128();
                self.usage.samples.insert(
                    account.id.clone(),
                    Sample {
                        fetched: now,
                        result: Ok(preview_usage(&account.plan, number, now)),
                    },
                );
            }
            cx.notify();
            return;
        }
        let ids = queued.iter().cloned().collect();
        // The worker uses try_send once per requested account.
        let (updates, rx) = async_channel::bounded(queued.len());
        if self
            .client
            .submit(Job::Usage(ids, updates), &self.query)
            .is_err()
        {
            return;
        }
        self.usage.pending = queued;
        self.usage.loading = Some(cx.spawn(async move |this, cx| {
            while let Ok((id, result)) = rx.recv().await {
                if this
                    .update(cx, |view, cx| {
                        let visible = view
                            .data
                            .rows
                            .get(view.visible_accounts.clone())
                            .unwrap_or_default();
                        let fetched = Timestamp::now().as_second();
                        let mut redraw = false;
                        for (id, result) in std::iter::once((id, result))
                            .chain(std::iter::from_fn(|| rx.try_recv().ok()))
                        {
                            redraw |= visible.iter().any(|a| a.id == id);
                            view.usage.pending.remove(&id);
                            view.usage.samples.insert(id, Sample { fetched, result });
                        }
                        if redraw && !view.hidden && view.page == Page::Accounts {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    return;
                }
            }
            let _ = this.update(cx, |view, cx| {
                view.usage.loading = None;
                view.usage.pending.clear();
                view.start_usage(cx);
                if !view.hidden {
                    cx.notify();
                }
            });
        }));
        if !self.hidden {
            cx.notify();
        }
    }

    pub(super) fn usage_button(&self, index: usize, account: &Account, cx: &Context<Self>) -> Div {
        let cell = row().w(px(28.)).flex_none().justify_center();
        if self.usage.refreshing(&account.id) {
            return cell.when(!self.hidden, |d| d.child(spinner(cx.theme())));
        }
        if !eligible(account) {
            return cell;
        }
        let id = account.id.clone();
        cell.child(
            Button::new(("usage-refresh", index))
                .ghost()
                .small()
                .rounded(cx.theme().radius)
                .icon(
                    Icon::empty()
                        .path("refresh")
                        .text_color(cx.theme().muted_foreground),
                )
                .disabled(!self.can_refresh_usage())
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.refresh_usage(Some(&id), cx);
                    cx.notify();
                })),
        )
    }
}

fn meter(
    title: &'static str,
    window: Option<UsageWindow>,
    empty: &'static str,
    now: i64,
    t: &Theme,
) -> Div {
    let used = window.map(|w| w.used_percent);
    let color = match used {
        Some(90..) => t.danger,
        Some(75..) => t.warning,
        Some(_) => t.link,
        None => t.muted_foreground,
    };
    let reset = match window {
        Some(w) => w
            .resets_at
            .and_then(|at| reset_text(at, now))
            .unwrap_or_else(|| "重置时间未知".to_owned()),
        None => empty.to_owned(),
    };
    let (used_text, remaining_text) = usage_labels(used);
    col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(bold(title, CAPTION))
        .child(
            row()
                .justify_between()
                .child(label(used_text, CAPTION, color).font_weight(FontWeight::MEDIUM))
                .child(label(remaining_text, CAPTION, t.muted_foreground)),
        )
        .child(
            div()
                .w_full()
                .h(px(5.))
                .rounded_full()
                .bg(t.border)
                .when_some(used, |bar, used| {
                    bar.child(
                        div()
                            .h_full()
                            .w(relative(f32::from(used) / 100.))
                            .rounded_full()
                            .bg(color),
                    )
                }),
        )
        .child(label(reset, CAPTION, t.muted_foreground).truncate())
}

fn usage_labels(used: Option<u8>) -> (String, String) {
    match used {
        Some(used) => (format!("已用 {used}%"), format!("剩余 {}%", 100 - used)),
        None => ("已用 --".into(), "剩余 --".into()),
    }
}

fn reset_text(at: i64, now: i64) -> Option<String> {
    Timestamp::from_second(at).ok()?;
    let mins = (at - now + 59) / 60;
    let left = match mins {
        ..=0 => return Some("待更新".into()),
        1..60 => format!("{mins}分钟"),
        60..1440 => format!("{}时{}分", mins / 60, mins % 60),
        _ => format!("{}天{}时", mins / 1440, mins / 60 % 24),
    };
    Some(left)
}

#[cfg(test)]
mod tests {
    use super::{Sample, Usage, UsageList, UsageWindow, reset_text, usage_labels};

    #[cfg(debug_assertions)]
    #[test]
    fn pro_shows_only_weekly_usage_before_and_after_loading() {
        let plus = super::preview_usage("plus", 2, 100);
        assert!(super::show_five_hours("plus"));
        assert!(plus.five_hours.is_some() && plus.week.is_some());
        for plan in ["pro", "Pro", " PRO "] {
            assert!(!super::show_five_hours(plan));
            let pro = super::preview_usage(plan, 2, 100);
            assert_eq!(pro.five_hours, None);
            assert_eq!(pro.week, plus.week);
        }
    }

    #[test]
    fn missing_usage_is_distinct_from_zero_and_full_usage() {
        assert_eq!(usage_labels(None), ("已用 --".into(), "剩余 --".into()));
        assert_eq!(
            usage_labels(Some(0)),
            ("已用 0%".into(), "剩余 100%".into())
        );
        assert_eq!(
            usage_labels(Some(100)),
            ("已用 100%".into(), "剩余 0%".into())
        );
    }

    #[test]
    fn manual_refresh_ignores_age_only_for_the_selected_row_and_deduplicates() {
        let mut list = UsageList::default();
        list.samples.insert(
            "a".into(),
            Sample {
                fetched: 100,
                result: Ok(Usage::default()),
            },
        );
        list.enqueue("a", None, 399);
        assert!(list.queued.is_empty());
        for id in ["a", "b", "a"] {
            list.enqueue(id, Some("a"), 399);
        }
        assert_eq!(list.queued.len(), 1);
        assert!(list.queued.contains("a"));
        list.pending = std::mem::take(&mut list.queued);
        list.enqueue("a", None, 400);
        list.enqueue("b", Some("b"), 400);
        assert!(!list.queued.contains("a"));
        assert!(list.queued.contains("b"));
        list.cancel();
        assert!(!list.refreshing("a") && !list.refreshing("b"));
        list.enqueue("a", None, 400);
        assert!(list.queued.contains("a"));
    }

    #[test]
    fn refresh_after_reset_once_then_resume_regular_interval() {
        let mut sample = Sample {
            fetched: 100,
            result: Ok(Usage {
                five_hours: Some(UsageWindow {
                    used_percent: 99,
                    resets_at: Some(130),
                }),
                week: None,
            }),
        };
        assert!(!sample.due(129));
        assert!(sample.due(130));
        sample.fetched = 130;
        assert!(!sample.due(131));
        assert!(sample.due(430));
    }

    #[test]
    fn countdown_rounds_up_and_never_claims_a_reset() {
        let now = 1800000000;
        for (offset, text) in [
            (0, "待更新"),
            (1, "1分钟"),
            (3660, "1时1分"),
            (90000, "1天1时"),
        ] {
            assert_eq!(reset_text(now + offset, now).as_deref(), Some(text));
        }
        assert_eq!(reset_text(i64::MAX, now), None);
    }
}
