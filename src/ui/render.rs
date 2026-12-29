use super::{Cmd, Manager, Page, components::*};
use gpui::{prelude::*, *};

impl Render for Manager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match self.page {
            Page::Accounts => "accounts",
            Page::Remark => "编辑备注",
            Page::Delete => "移除账号",
        };
        let (header, body) = match self.page {
            Page::Accounts => (self.account_toolbar(cx), self.list(cx)),
            Page::Remark | Page::Delete => (
                row()
                    .gap_3()
                    .child(self.button("", "back", GRAY, Cmd::Go(Page::Accounts), cx))
                    .child(bold(title, 24.))
                    .child(div().flex_1()),
                self.account_action(cx),
            ),
        };
        let mut content =
            col()
                .p_8()
                .gap_5()
                .flex_1()
                .h_full()
                .min_w_0()
                .child(header.h(px(38.)).when(
                    self.busy && self.active_switch.is_none() && !self.data.needs_poll(),
                    |d| {
                        d.when(!self.hidden, |d| d.child(spinner())).child(label(
                            "处理中…",
                            13.,
                            GRAY,
                        ))
                    },
                ));
        if self.data.logging_in {
            content = content.child(
                row()
                    .gap_3()
                    .p_3()
                    .bg(rgb(TINT))
                    .rounded(px(10.))
                    .when(!self.hidden, |d| d.child(spinner()))
                    .child(
                        label(
                            "请在浏览器中完成 Codex 登录，登录成功后将自动保存账号。",
                            13.,
                            BLUE,
                        )
                        .flex_1(),
                    )
                    .child(self.button("取消登录", "", INK, Cmd::CancelLogin, cx)),
            );
        }
        if self.tray.is_none() && (!self.busy || self.active_switch.is_some()) {
            content = content.child(label("托盘不可用，关闭窗口将退出管理器。", 13., RED));
        }
        if self.data.pending {
            content = content.child(label(
                "上次操作中断，尚未确认桌面状态。已暂停变更。",
                13.,
                RED,
            ));
        }
        if let Some((notice, error)) = self.notice
            && (error || self.data.switching.is_none())
        {
            content = content.child(
                row()
                    .gap_2()
                    .child(icon("info", 17., if error { RED } else { BLUE }))
                    .child(label(notice, 13., if error { RED } else { BLUE }).flex_1())
                    .child(self.button("", "x", GRAY, Cmd::Dismiss, cx)),
            );
        }
        row().size_full().bg(rgb(WHITE)).text_color(rgb(INK)).child(
            content.child(
                div()
                    .id(SharedString::from(format!("body-{title}")))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            ),
        )
    }
}
