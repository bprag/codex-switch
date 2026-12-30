use super::{Cmd, Manager, Page, components::*};
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Icon, Sizable,
    button::{Button, ButtonVariants},
};

impl Render for Manager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.theme();
        let title = "移除账号";
        let (header, body) = match self.page {
            Page::Accounts => (
                self.account_toolbar(cx),
                self.list(window.viewport_size().width, cx),
            ),
            Page::Delete => (
                row()
                    .gap_3()
                    .child(self.button("", "back", Tone::Normal, Cmd::Go(Page::Accounts), cx))
                    .child(bold(title, TITLE))
                    .child(div().flex_1()),
                self.account_action(cx),
            ),
        };
        let mut content = col().p_6().gap_5().flex_1().h_full().min_w_0().child(
            header.flex_none().h(px(38.)).when(
                self.busy
                    && !self.starting_login
                    && !self.refreshing_list
                    && self.active_switch.is_none()
                    && !self.data.needs_poll(),
                |d| {
                    d.when(!self.hidden, |d| d.child(spinner(t))).child(label(
                        "处理中…",
                        BODY,
                        t.muted_foreground,
                    ))
                },
            ),
        );
        if self.data.logging_in {
            content = content.child(
                row()
                    .gap_3()
                    .p_3()
                    .bg(t.accent)
                    .rounded(t.radius_lg)
                    .child(
                        label(
                            "请在浏览器中完成 Codex 登录，登录成功后将自动保存账号。",
                            BODY,
                            t.link,
                        )
                        .flex_1(),
                    )
                    .child(self.button("取消登录", "", Tone::Normal, Cmd::CancelLogin, cx)),
            );
        }
        if self.tray.is_none()
            && (!self.busy || self.refreshing_list || self.active_switch.is_some())
        {
            let message = if cfg!(windows) {
                "正在重新连接系统托盘。恢复前关闭窗口将退出管理器。"
            } else {
                "托盘不可用，关闭窗口将退出管理器。"
            };
            content = content.child(label(message, BODY, t.danger));
        }
        if self.data.pending {
            content = content.child(label(
                "上次操作中断，尚未确认桌面状态。已暂停变更。",
                BODY,
                t.danger,
            ));
        }
        let canvas = row().size_full().bg(t.muted);
        #[cfg(target_os = "macos")]
        let canvas = canvas.pt(super::window::titlebar_inset(window));
        let body = if self.page == Page::Accounts {
            // The virtual list needs a bounded viewport and owns its scroll offset.
            body.flex_1().min_h_0().overflow_hidden().into_any_element()
        } else {
            div()
                .id(SharedString::from(format!("body-{title}")))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(body)
                .into_any_element()
        };
        canvas
            .text_color(t.foreground)
            .child(content.child(body))
            .when_some(self.notice, |canvas, (notice, error)| {
                if !error && self.data.switching.is_some() {
                    return canvas;
                }
                canvas.child(
                    row()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(76.))
                        .justify_center()
                        .child(
                            row()
                                .occlude()
                                .max_w(relative(0.9))
                                .gap_2()
                                .pl_3()
                                .pr_2()
                                .py_2()
                                .bg(t.background)
                                .rounded(t.radius_lg)
                                .border_1()
                                .border_color(t.border)
                                .shadow_md()
                                .child(icon("info", 17., if error { t.danger } else { t.link }))
                                .child(label(notice, BODY, t.foreground).min_w_0())
                                .child(
                                    Button::new("dismiss-notice")
                                        .ghost()
                                        .small()
                                        .icon(
                                            Icon::empty().path("x").text_color(t.muted_foreground),
                                        )
                                        .on_click(cx.listener(|view, _, w, cx| {
                                            view.dispatch(Cmd::Dismiss, w, cx)
                                        })),
                                ),
                        ),
                )
            })
            .children(gpui_component::Root::render_dialog_layer(window, cx))
    }
}
