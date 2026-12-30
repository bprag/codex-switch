use super::{Cmd, Manager, OpenMode, components::*};
use codex_switch::model::{Account, Slot};
use gpui::{prelude::*, *};
use gpui_component::{ActiveTheme, Disableable, Theme, input::Input, tooltip::Tooltip};

fn card_columns(width: Pixels) -> u16 {
    // Leave room for the two usage meters, including the window margins and grid gaps.
    if width >= px(1700.) {
        4
    } else if width >= px(1280.) {
        3
    } else if width >= px(860.) {
        2
    } else {
        1
    }
}

impl Manager {
    pub(super) fn account_toolbar(&self, cx: &Context<Self>) -> Div {
        let t = cx.theme();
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
                    .rounded(t.radius)
                    .bg(t.background)
                    .border_1()
                    .border_color(t.border)
                    .child(icon("search", 16., t.muted_foreground))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(Input::new(&self.search).appearance(false)),
                    ),
            )
            .child(self.theme_selector(cx))
            .when(self.switch_guard.is_some(), |d| {
                d.child(self.button("停止等待", "", Tone::Normal, Cmd::CancelOpen, cx))
            })
            .when(
                self.starting_login
                    || self.data.logging_in
                    || (!self.data.needs_poll() && (!self.busy || self.refreshing_list)),
                |d| d.child(self.button("新增账号", "plus", Tone::Primary, Cmd::Login, cx)),
            )
    }

    pub(super) fn list(&self, width: Pixels, cx: &Context<Self>) -> Div {
        let t = cx.theme();
        let list = col().w_full().gap_3();
        if self.data.rows.is_empty() {
            let empty = self.query.search.is_empty();
            return list.child(
                col()
                    .h(px(318.))
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(illustration(t))
                    .child(bold(
                        if empty {
                            "还没有保存的账号"
                        } else {
                            "没有找到匹配的账号"
                        },
                        TITLE,
                    ))
                    .child(label(
                        if empty {
                            "点击「+」，通过 Codex 登录后自动保存。"
                        } else {
                            "请尝试其他搜索关键词。"
                        },
                        BODY,
                        t.muted_foreground,
                    )),
            );
        }
        let now = jiff::Timestamp::now().as_second();
        let columns = card_columns(width);
        let stride = usize::from(columns);
        let rows = self.data.rows.len().div_ceil(stride);
        let cards =
            uniform_list(
                "account-rows",
                rows,
                cx.processor(move |view, range: std::ops::Range<usize>, _, cx| {
                    let accounts = &view.data.rows;
                    let end = (range.end * stride).min(accounts.len());
                    view.visible_accounts = range.start * stride..end;
                    range
                        .map(|row| {
                            let start = row * stride;
                            // Keep the same row height for missing usage, empty plans and partial rows.
                            div()
                                .grid()
                                .grid_cols(columns)
                                .gap_4()
                                .w_full()
                                .h(px(204.))
                                .pb_4()
                                .children((start..(start + stride).min(end)).map(|index| {
                                    view.account_card(index, &accounts[index], now, cx)
                                }))
                        })
                        .collect()
                }),
            )
            .track_scroll(self.account_scroll.clone())
            .with_sizing_behavior(ListSizingBehavior::Auto)
            .w_full()
            .flex_1()
            .min_h_0();
        list.child(row().gap_2().child(bold("账号", HEADING)).child(label(
            self.data.count.to_string(),
            CAPTION,
            t.muted_foreground,
        )))
        .child(cards)
    }

    fn account_card(&self, index: usize, a: &Account, now: i64, cx: &Context<Self>) -> Div {
        let t = cx.theme();
        let name = card_title(&a.remark, &a.email, &a.nickname);
        let current = self.data.is_current(a);
        let title = title_label(index, name);
        let identity = col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(title)
            .children(account_subtitle(a.slot, &a.plan, current, t));
        let actions = row()
            .flex_none()
            .gap_0()
            .when_some(a.slot.filter(|_| !current), |r, slot| {
                if self.switch_target() == Some(slot) {
                    return r.child(
                        row()
                            .size(px(35.))
                            .justify_center()
                            .when(!self.hidden, |d| d.child(spinner(t))),
                    );
                }
                r.child(
                    Self::card_action(("switch", index), "swap", cx)
                        .tooltip("切换账号")
                        .disabled(self.active_switch.is_some())
                        .on_click(cx.listener(move |view, _, w, cx| {
                            view.dispatch(Cmd::Open(slot, OpenMode::Switch), w, cx)
                        })),
                )
            })
            .child(Self::more_actions(index, a, cx));
        let header = row()
            .flex_grow()
            .gap_2()
            .child(avatar(name, t))
            .child(identity)
            .child(actions);
        panel(t)
            .p_4()
            .min_w_0()
            .gap_3()
            .when(current, |card| card.border_color(t.link))
            .child(header)
            .child(
                row()
                    .border_t_1()
                    .border_color(t.border)
                    .pt_3()
                    .gap_2()
                    .child(self.usage.meters(a, now, t))
                    .child(self.usage_button(index, a, cx)),
            )
    }
}

// Use the final flex bounds, not the tentative width from the grid's measurement pass.
fn title_label(index: usize, name: &str) -> impl IntoElement {
    let title = SharedString::from(name.to_owned());
    let tooltip = title.clone();
    div()
        .id(("account-title", index))
        .w_full()
        .h(px(BODY.height))
        .overflow_hidden()
        .font_weight(FontWeight::SEMIBOLD)
        .tooltip(move |w, cx| Tooltip::new(tooltip.clone()).max_w(px(420.)).build(w, cx))
        .child(
            canvas(
                move |bounds, window, _| {
                    let style = window.text_style();
                    let shape = |text: SharedString| {
                        let run = style.to_run(text.len());
                        window
                            .text_system()
                            .shape_line(text, px(BODY.size), &[run], None)
                    };
                    let line = shape(title);
                    let width = bounds.size.width;
                    if line.width <= width {
                        return line;
                    }
                    let dots = shape("...".into());
                    let mut end = line.index_for_x(width - dots.width).unwrap_or(0);
                    while end > 0 {
                        let clipped = shape(format!("{}...", &line.text[..end]).into());
                        if clipped.width <= width {
                            return clipped;
                        }
                        // Kerning can change when the last glyph is followed by dots.
                        end = line.text[..end].char_indices().next_back().unwrap().0;
                    }
                    dots
                },
                |bounds, line, window, cx| {
                    let _ = line.paint(bounds.origin, bounds.size.height, window, cx);
                },
            )
            .size_full(),
        )
}

fn card_title<'a>(remark: &'a str, email: &'a str, nickname: &'a str) -> &'a str {
    [remark, email, nickname]
        .into_iter()
        .map(str::trim)
        .find(|value| !value.is_empty())
        .unwrap_or("未命名账号")
}

fn account_subtitle(slot: Option<Slot>, plan: &str, current: bool, t: &Theme) -> Option<Div> {
    let detail = match slot {
        Some(Slot::Default) => "默认账号",
        Some(Slot::Private(_)) => "",
        None => "未关联配置",
    };
    if plan.is_empty() && !current && detail.is_empty() {
        return None;
    }
    Some(
        row()
            .w_full()
            .gap_2()
            .when(!plan.is_empty(), |r| {
                r.child(
                    label(plan.to_owned(), CAPTION, t.muted_foreground)
                        .flex_none()
                        .max_w(px(68.))
                        .truncate()
                        .px_2()
                        .py(px(2.))
                        .rounded(t.radius)
                        .bg(t.muted),
                )
            })
            .when(current, |r| {
                r.child(
                    label("当前账号", CAPTION, t.link)
                        .font_weight(FontWeight::MEDIUM)
                        .flex_none(),
                )
            })
            .when(!detail.is_empty(), |r| {
                r.child(
                    label(detail, CAPTION, t.muted_foreground)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
            }),
    )
}

fn illustration(t: &Theme) -> Div {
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
                .bg(t.accent)
                .child(
                    div()
                        .mt_3()
                        .ml_3()
                        .h(px(5.))
                        .w(px(42.))
                        .rounded_full()
                        .bg(t.link.opacity(0.5)),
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
                .bg(t.background)
                .border_1()
                .border_color(t.border)
                .shadow_sm()
                .px_3()
                .gap_2()
                .child(
                    row()
                        .size(px(33.))
                        .rounded_full()
                        .bg(t.accent)
                        .justify_center()
                        .child(icon("user", 20., t.link)),
                )
                .child(
                    col()
                        .gap_2()
                        .child(
                            div()
                                .w(px(35.))
                                .h(px(5.))
                                .rounded_full()
                                .bg(t.link.opacity(0.6)),
                        )
                        .child(div().w(px(25.)).h(px(5.)).rounded_full().bg(t.accent)),
                ),
        )
        .child(
            row()
                .absolute()
                .left(px(12.))
                .top(px(59.))
                .size(px(37.))
                .rounded_full()
                .bg(t.primary)
                .justify_center()
                .child(icon("switch", 30., t.primary_foreground)),
        )
}

#[cfg(test)]
mod tests {
    use super::{Slot, Theme, account_subtitle, card_columns, card_title, px};

    #[test]
    fn card_title_prefers_remark_then_email() {
        let email = "long.account.name+workspace@example.com";
        assert_eq!(card_title("工作账号", email, "Alex"), "工作账号");
        assert_eq!(card_title("", email, "Alex"), email);
        assert_eq!(card_title("", "", "Alex"), "Alex");
    }

    #[test]
    fn cards_fit_the_minimum_window_and_expand_on_wide_screens() {
        assert_eq!(card_columns(px(800.)), 1);
        assert_eq!(card_columns(px(890.)), 2);
        assert_eq!(card_columns(px(1000.)), 2);
        assert_eq!(card_columns(px(1280.)), 3);
        assert_eq!(card_columns(px(1720.)), 4);
    }

    #[test]
    fn private_account_subtitle_only_shows_plan_and_status() {
        let t = &Theme::default();
        let slot = Some(Slot::Private(uuid::Uuid::new_v4()));
        assert!(account_subtitle(slot, "", false, t).is_none());
        assert!(account_subtitle(slot, "pro", false, t).is_some());
        assert!(account_subtitle(slot, "", true, t).is_some());
        assert!(account_subtitle(slot, "pro", true, t).is_some());
    }
}
