use super::{Cmd, Manager, OpenMode, Page, components::*};
use codex_switch::model::Account;
use gpui::{prelude::*, *};
use gpui_component::{
    Icon,
    button::Button,
    input::Input,
    menu::{DropdownMenu, PopupMenuItem},
};

impl Manager {
    pub(super) fn more_actions(
        &self,
        index: usize,
        a: &Account,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        let id = a.id.clone();
        let slot = a.slot;
        let bound = a.bound();
        // GPUI 0.2.2 retains invalidator entries for retired keyed entities.
        // Reuse the visible row's button, popover and dropdown across page changes.
        Button::new(("more", index))
            .icon(Icon::empty().path("more"))
            .size(px(35.))
            .rounded(px(8.))
            .dropdown_menu_with_anchor(Corner::TopRight, move |menu, _, cx| {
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
                    let item = if matches!(cmd, Cmd::Select(_, Page::Delete)) {
                        PopupMenuItem::element(move |_, _| label(title, 14., RED))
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
                    .item(item("编辑备注", Cmd::Select(id.clone(), Page::Remark)));
                if cfg!(target_os = "macos") {
                    match slot {
                        Some(s) if bound => {
                            menu = menu.item(item("打开并登录", Cmd::Open(s, OpenMode::Login)))
                        }
                        None => menu = menu.item(item("通过 Codex 登录", Cmd::Login)),
                        _ => (),
                    }
                }
                menu.separator()
                    .item(item("移除账号", Cmd::Select(id.clone(), Page::Delete)))
            })
    }

    pub(super) fn account_action(&self, cx: &Context<Self>) -> Div {
        let Some(a) = &self.selected else {
            return col();
        };
        if self.page == Page::Delete {
            return panel().child(bold(format!("移除 {} 的本地资料？",a.name()),17.).truncate())
                .when_some(a.slot, |d, s| d.child(pair("ChatGPT 目录", s.location())))
                .child(label("将删除该账号的本地资料和凭据引用，并清除管理器数据库备份。配置目录、官方登录和会话会保留。移除后此配置不再出现在启动列表中。",14.,GRAY))
                .child(row().gap_3().child(self.button("取消","",INK,Cmd::Go(Page::Accounts),cx))
                    .child(self.button("确认移除","",RED,Cmd::Remove,cx)));
        }
        panel()
            .child(bold(a.name(), 17.).truncate())
            .child(Input::new(&self.remark))
            .child(
                row()
                    .gap_3()
                    .child(self.button("取消", "", INK, Cmd::Go(Page::Accounts), cx))
                    .child(self.button("保存备注", "", BLUE, Cmd::Change, cx)),
            )
    }
}
