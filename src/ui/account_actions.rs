use super::{Cmd, Manager, Page, components::*};
use codex_switch::model::Account;
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Icon, WindowExt,
    button::{Button, ButtonVariants},
    dialog::DialogButtonProps,
    input::Input,
    menu::{DropdownMenu, PopupMenuItem},
};

impl Manager {
    pub(super) fn card_action(
        id: (&'static str, usize),
        glyph: &'static str,
        cx: &Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .icon(Icon::empty().path(glyph))
            .size(px(35.))
            .rounded(cx.theme().radius)
    }

    pub(super) fn more_actions(
        index: usize,
        a: &Account,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        let id = a.id.clone();
        let slot = a.slot;
        let bound = a.bound();
        // GPUI 0.2.2 retains invalidator entries for retired keyed entities.
        // Reuse the visible card's button, popover and dropdown across searches.
        Self::card_action(("more", index), "more", cx).dropdown_menu_with_anchor(
            Corner::TopRight,
            move |menu, _, cx| {
                // A snapshot can change under an open menu. Dismiss it and
                // also reject clicks queued before dismissal was delivered.
                let owner = SharedString::from(id.clone());
                let current = move |manager: &Manager| {
                    manager.page == Page::Accounts
                        && manager.data.rows.get(index).is_some_and(|row| {
                            row.id == owner.as_ref() && row.slot == slot && row.bound() == bound
                        })
                };
                if let Some(manager) = view.upgrade() {
                    let current = current.clone();
                    let observer = cx.observe(&manager, move |_, manager, cx| {
                        if !current(manager.read(cx)) {
                            cx.emit(DismissEvent);
                        }
                    });
                    cx.on_release(move |_, _| drop(observer)).detach();
                }
                let item = |title: &'static str, cmd: Cmd| {
                    let view = view.clone();
                    let current = current.clone();
                    let item = if matches!(cmd, Cmd::SelectDelete(_)) {
                        PopupMenuItem::element(move |_, cx| label(title, BODY, cx.theme().danger))
                    } else {
                        PopupMenuItem::new(title)
                    };
                    item.on_click(move |_, w, cx| {
                        let _ = view.update(cx, |v, cx| {
                            if current(v) {
                                v.dispatch(cmd.clone(), w, cx);
                            }
                        });
                    })
                };
                let mut menu = menu
                    .min_w(px(152.))
                    .item(item("编辑备注", Cmd::EditRemark(id.clone())));
                if slot.is_none() {
                    menu = menu.item(item("通过 Codex 登录", Cmd::Login));
                }
                menu.separator()
                    .item(item("移除账号", Cmd::SelectDelete(id.clone())))
            },
        )
    }

    pub(super) fn account_action(&self, cx: &Context<Self>) -> Div {
        let t = cx.theme();
        let Some(a) = &self.selected else {
            return col();
        };
        let warning = "将删除该账号的本地资料和凭据引用，并清除管理器数据库备份。配置目录、官方登录和会话会保留。移除后此配置不再出现在启动列表中。";
        panel(t)
            .child(bold(format!("移除 {} 的本地资料？", a.name()), HEADING).truncate())
            .when_some(a.slot, |d, s| {
                d.child(pair("ChatGPT 目录", s.location(), t))
            })
            .child(label(warning, BODY, t.muted_foreground))
            .child(
                row()
                    .gap_3()
                    .child(self.button("取消", "", Tone::Normal, Cmd::Go(Page::Accounts), cx))
                    .child(self.button("确认移除", "", Tone::Danger, Cmd::Remove, cx)),
            )
    }

    pub(super) fn edit_remark(&self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.data.rows.iter().find(|a| a.id == id) else {
            return;
        };
        let identity = if account.email.trim().is_empty() {
            account.name()
        } else {
            account.email.clone()
        };
        let input = self.remark.clone();
        input.update(cx, |state, cx| {
            state.set_value(account.remark.clone(), w, cx)
        });
        let view = cx.weak_entity();
        w.open_dialog(cx, move |dialog, window, cx| {
            let view = view.clone();
            let id = id.clone();
            let t = cx.theme();
            let header = row().gap_3().pr_6().child(avatar(&identity, t)).child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(bold("编辑备注", HEADING))
                    .child(
                        label(identity.clone(), CAPTION, t.muted_foreground)
                            .font_weight(FontWeight::NORMAL)
                            .truncate(),
                    ),
            );
            let field = col()
                .gap_2()
                .child(
                    row()
                        .justify_between()
                        .child(
                            label("账号备注", BODY, t.foreground).font_weight(FontWeight::MEDIUM),
                        )
                        .child(label("最多 80 个字符", CAPTION, t.muted_foreground)),
                )
                .child(Input::new(&input).cleanable(true));
            dialog
                .width(px(420.).min(window.viewport_size().width - px(32.)))
                .title(header)
                .confirm()
                .close_button(true)
                .button_props(
                    DialogButtonProps::default()
                        .cancel_text("取消")
                        .ok_text("保存"),
                )
                .child(field)
                .on_ok(move |_, w, cx| {
                    view.update(cx, |manager, cx| {
                        if manager.busy
                            || manager.data.logging_in
                            || manager.data.switching.is_some()
                        {
                            return false;
                        }
                        manager.dispatch(Cmd::Change(id.clone()), w, cx);
                        manager.busy
                    })
                    .unwrap_or(true)
                })
        });
        self.remark.update(cx, |state, cx| state.focus(w, cx));
    }
}
