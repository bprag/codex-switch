use super::{Cmd, Manager, OpenMode, components::*, usage};
use codex_switch::model::{PAGE, Slot};
use gpui::{prelude::*, *};
use gpui_component::input::Input;

impl Manager {
    pub(super) fn account_toolbar(&self, cx: &Context<Self>) -> Div {
        row()
            .gap_3()
            .w_full()
            .child(
                row()
                    .h(px(36.))
                    .flex_1()
                    .min_w_0()
                    .px_3()
                    .gap_1()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(LINE))
                    .child(icon("search", 16., GRAY))
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.search).appearance(false)),
                    ),
            )
            .when(self.switch_guard.is_some(), |d| {
                d.child(self.button("停止等待", "", INK, Cmd::CancelOpen, cx))
            })
            .when(!self.data.needs_poll() && !self.busy, |d| {
                d.child(self.button("新增账号", "plus", BLUE, Cmd::Login, cx))
            })
    }

    pub(super) fn list(&self, cx: &Context<Self>) -> Div {
        let mut list = col().gap_5();
        if self.data.rows.is_empty() {
            let empty = self.query.search.is_empty();
            return list.child(
                col()
                    .h(px(318.))
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(illustration())
                    .child(bold(
                        if empty {
                            "还没有保存的账号"
                        } else {
                            "没有找到匹配的账号"
                        },
                        19.,
                    ))
                    .child(label(
                        if empty {
                            "点击「新增账号」，通过 Codex 登录后自动保存。"
                        } else {
                            "请尝试其他搜索关键词。"
                        },
                        14.,
                        GRAY,
                    )),
            );
        }
        let now = chrono::Utc::now().timestamp();
        let mut rows = col()
            .border_1()
            .border_color(rgb(LINE))
            .rounded(px(12.))
            .overflow_hidden()
            .child(
                row()
                    .px_4()
                    .h(px(36.))
                    .bg(rgb(SNOW))
                    .child(label(format!("账号  ·  {}", self.data.count), 12., GRAY).flex_1())
                    .when(cfg!(target_os = "macos"), |r| r.child(usage::headers()))
                    .child(label("操作", 12., GRAY).w(px(106.))),
            );
        for (index, a) in self.data.rows.iter().enumerate() {
            let name = a.name();
            let current = self.data.is_current(a);
            let subtitle = account_subtitle(a.slot, &name, &a.email, current);
            rows = rows.child(
                row()
                    .h(px(79.))
                    .px_4()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap_3()
                            .pr_2()
                            .child(avatar(&name))
                            .child(
                                col()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .child(bold(name, 14.).truncate())
                                    .children(subtitle),
                            ),
                    )
                    .when(cfg!(target_os = "macos"), |r| {
                        r.child(self.usage.columns(a, now))
                            .child(self.usage_button(index, a, cx))
                    })
                    .child(
                        row()
                            .gap_1()
                            .w(px(106.))
                            .justify_end()
                            .when_some(a.slot.filter(|_| !current), |r, slot| {
                                r.child(self.button(
                                    "切换",
                                    "",
                                    INK,
                                    Cmd::Open(slot, OpenMode::Switch),
                                    cx,
                                ))
                            })
                            .child(self.more_actions(index, a, cx)),
                    ),
            );
        }
        list = list.child(rows);
        let n = self.query.page;
        let pages = self.data.count.div_ceil(PAGE);
        list.when(pages > 1, |list| {
            list.child(
                row()
                    .justify_end()
                    .gap_2()
                    .when(n > 0, |d| {
                        d.child(self.button("上一页", "", INK, Cmd::Page(n - 1), cx))
                    })
                    .when(n + 1 < pages, |d| {
                        d.child(self.button("下一页", "", INK, Cmd::Page(n + 1), cx))
                    }),
            )
        })
    }
}

fn account_subtitle(slot: Option<Slot>, name: &str, email: &str, current: bool) -> Option<Div> {
    let detail = match slot {
        Some(Slot::Default) if email.is_empty() || email == name => "默认账号".into(),
        Some(Slot::Default) => format!("默认账号 · {email}"),
        Some(Slot::Private(_)) if email == name => String::new(),
        Some(Slot::Private(_)) => email.into(),
        None if email == name => "未关联配置".into(),
        None => shown(email),
    };
    if !current && detail.is_empty() {
        return None;
    }
    Some(
        row()
            .gap_2()
            .when(current, |r| {
                r.child(
                    label("当前账号", 12., BLUE)
                        .font_weight(FontWeight::MEDIUM)
                        .flex_none(),
                )
            })
            .when(!detail.is_empty(), |r| {
                r.child(label(detail, 12., GRAY).min_w_0().truncate())
            }),
    )
}

fn illustration() -> Div {
    div()
        .relative()
        .w(px(154.))
        .h(px(102.))
        .mb_2()
        .child(
            div()
                .absolute()
                .left(px(8.))
                .top(px(2.))
                .w(px(102.))
                .h(px(68.))
                .rounded(px(14.))
                .bg(rgb(TINT))
                .child(
                    div()
                        .mt_3()
                        .ml_3()
                        .h(px(5.))
                        .w(px(42.))
                        .rounded_full()
                        .bg(rgb(0xbabefb)),
                ),
        )
        .child(
            row()
                .absolute()
                .left(px(31.))
                .top(px(23.))
                .w(px(110.))
                .h(px(71.))
                .rounded(px(14.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(0xcacdf7))
                .shadow_sm()
                .px_3()
                .gap_2()
                .child(
                    row()
                        .size(px(33.))
                        .rounded_full()
                        .bg(rgb(TINT))
                        .justify_center()
                        .child(icon("user", 20., BLUE)),
                )
                .child(
                    col()
                        .gap_2()
                        .child(div().w(px(35.)).h(px(5.)).rounded_full().bg(rgb(0xadb0f4)))
                        .child(div().w(px(25.)).h(px(5.)).rounded_full().bg(rgb(0xd9dbfc))),
                ),
        )
        .child(
            row()
                .absolute()
                .left(px(12.))
                .top(px(59.))
                .size(px(37.))
                .rounded_full()
                .bg(rgb(ORBIT))
                .justify_center()
                .child(icon("switch", 30., WHITE)),
        )
}

#[cfg(test)]
mod tests {
    use super::{Slot, account_subtitle};

    #[test]
    fn private_account_subtitle_only_shows_current_status_or_a_distinct_email() {
        let slot = Some(Slot::Private(uuid::Uuid::new_v4()));
        let email = "alex@example.com";
        assert!(account_subtitle(slot, email, email, false).is_none());
        assert!(account_subtitle(slot, "Alex", "", false).is_none());
        assert!(account_subtitle(slot, email, email, true).is_some());
        assert!(account_subtitle(slot, "Alex", email, false).is_some());
    }
}
