//! The list caches only the last display values, by stable account id.
use super::{Manager, Page, components::*};
use chrono::{DateTime, Local, Utc};
use codex_switch::{
    model::{Account, PAGE, USAGE_VALIDITY, Usage, UsageWindow},
    service::Job,
};
use gpui::{prelude::*, *};
use gpui_component::{
    Disableable, Icon, Sizable,
    button::{Button, ButtonVariants},
};
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};
use switch_core::{Fault, Result};

const COLUMN: f32 = 174.;
const METER: f32 = 150.;
const REFRESH_WIDTH: f32 = 38.;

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
        let clock = cfg!(target_os = "macos").then(|| {
            cx.spawn(async move |this, cx| {
                let mut delay = 30;
                loop {
                    cx.background_executor()
                        .timer(Duration::from_secs(delay))
                        .await;
                    let Ok(next) = this.update(cx, |view, cx| {
                        view.refresh_usage(None, cx);
                        if !view.hidden && view.page == Page::Accounts && !view.data.rows.is_empty()
                        {
                            cx.notify();
                        }
                        // Keep countdowns current and wake at the next account's deadline.
                        let now = Utc::now().timestamp();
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
            })
        });
        Self {
            _clock: clock,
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

    pub(super) fn columns(&self, account: &Account, now: i64) -> Div {
        let sample = self.samples.get(&account.id);
        let unavailable = match sample.map(|s| s.result) {
            _ if !eligible(account) => "未关联",
            Some(Ok(usage)) => {
                return row()
                    .child(meter(usage.five_hours, now))
                    .child(meter(usage.week, now));
            }
            Some(Err(Fault::IdentityMismatch)) => "账号不匹配",
            Some(Err(Fault::LoginNotFound)) => "需登录",
            Some(Err(_)) => "获取失败",
            None if self.refreshing(&account.id) => "获取中…",
            None => "暂无数据",
        };
        row()
            .child(placeholder(unavailable))
            .child(placeholder(unavailable))
    }
}

fn eligible(account: &Account) -> bool {
    account.slot.is_some() && account.bound()
}

impl Manager {
    fn can_refresh_usage(&self) -> bool {
        cfg!(target_os = "macos")
            && self.page == Page::Accounts
            && !self.busy
            && !self.data.pending
            && !self.data.needs_poll()
    }

    pub(super) fn refresh_usage(&mut self, only: Option<&str>, cx: &mut Context<Self>) {
        if !self.can_refresh_usage() {
            return;
        }
        let now = Utc::now().timestamp();
        self.usage.samples.retain(|id, sample| {
            !sample.due(now) || self.data.rows.iter().any(|row| row.id == *id)
        });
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
        let ids: Vec<_> = queued.iter().cloned().collect();
        if self.preview {
            // Synthetic rows only. Never resolve a real login in preview mode.
            #[cfg(debug_assertions)]
            for id in ids {
                let now = Utc::now().timestamp();
                let percent = id.as_bytes()[0] % 90;
                let usage = Usage {
                    five_hours: Some(UsageWindow {
                        used_percent: percent,
                        resets_at: Some(now + 8100),
                    }),
                    week: Some(UsageWindow {
                        used_percent: 100 - percent,
                        resets_at: Some(now + 287000),
                    }),
                };
                self.usage.samples.insert(
                    id,
                    Sample {
                        fetched: now,
                        result: Ok(usage),
                    },
                );
            }
            cx.notify();
            return;
        }
        let (updates, rx) = async_channel::bounded(PAGE);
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
                        view.usage.pending.remove(&id);
                        view.usage.samples.insert(
                            id,
                            Sample {
                                fetched: Utc::now().timestamp(),
                                result,
                            },
                        );
                        if !view.hidden {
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
        let cell = row().w(px(REFRESH_WIDTH)).flex_none();
        if !eligible(account) || self.usage.refreshing(&account.id) {
            return cell;
        }
        let id = account.id.clone();
        cell.child(
            Button::new(("usage-refresh", index))
                .ghost()
                .small()
                .rounded(px(6.))
                .icon(Icon::empty().path("refresh").text_color(rgb(GRAY)))
                .disabled(!self.can_refresh_usage())
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.refresh_usage(Some(&id), cx);
                    cx.notify();
                })),
        )
    }
}

pub(super) fn headers() -> Div {
    row()
        .child(label("5 小时用量", 12., GRAY).w(px(COLUMN)))
        .child(label("7 天用量", 12., GRAY).w(px(COLUMN)))
        .child(div().w(px(REFRESH_WIDTH)).flex_none())
}

fn placeholder(text: &'static str) -> Div {
    label(text, 12., GRAY).w(px(COLUMN))
}

fn meter(window: Option<UsageWindow>, now: i64) -> Div {
    let Some(window) = window else {
        return placeholder("未提供");
    };
    let used = window.used_percent;
    let color = match used {
        90.. => RED,
        75.. => 0xb36810,
        _ => BLUE,
    };
    let reset = window
        .resets_at
        .and_then(|at| reset_text(at, now))
        .unwrap_or_else(|| "重置时间未知".to_owned());
    col()
        .w(px(COLUMN))
        .gap_1()
        .child(
            row()
                .w(px(METER))
                .justify_between()
                .child(label(format!("已用 {used}%"), 12., color).font_weight(FontWeight::SEMIBOLD))
                .child(label(format!("剩余 {}%", 100 - used), 12., GRAY)),
        )
        .child(
            div()
                .w(px(METER))
                .h(px(5.))
                .rounded_full()
                .bg(rgb(LINE))
                .child(
                    div()
                        .h_full()
                        .w(relative(f32::from(used) / 100.))
                        .rounded_full()
                        .bg(rgb(color)),
                ),
        )
        .child(label(reset, 11.5, GRAY))
}

fn reset_text(at: i64, now: i64) -> Option<String> {
    let local = DateTime::<Utc>::from_timestamp(at, 0)?.with_timezone(&Local);
    let mins = (at - now + 59) / 60;
    let left = match mins {
        ..=0 => "待更新".to_owned(),
        1..60 => format!("{mins}分钟"),
        60..1440 => format!("{}时{}分", mins / 60, mins % 60),
        _ => format!("{}天{}时", mins / 1440, mins / 60 % 24),
    };
    Some(format!("{} · {left}", local.format("%m/%d %H:%M")))
}

#[cfg(test)]
mod tests {
    use super::{Sample, Usage, UsageList, UsageWindow, reset_text};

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
            assert!(reset_text(now + offset, now).unwrap().ends_with(text));
        }
        assert_eq!(reset_text(i64::MAX, now), None);
    }
}
