use super::{Cmd, Manager};
#[cfg(target_os = "macos")]
use codex_switch::platform::uninstall;
use gpui::{prelude::*, *};
use gpui_component::{
    WindowExt,
    button::{Button, ButtonVariants},
    dialog::DialogButtonProps,
};

#[cfg(windows)]
pub(super) const MENU_LABEL: &str = "清除本地数据…";
#[cfg(target_os = "macos")]
pub(super) const MENU_LABEL: &str = "卸载 Codex Switch…";

pub(super) struct Uninstalling;
impl Global for Uninstalling {}

impl Manager {
    pub(super) fn confirm_uninstall(&self, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        let (title, description, confirm) = (
            "清除 Codex Switch 本地数据？",
            "这会删除所有版本共用的账号资料、备注和备用登录，并退出程序。当前 Codex 登录和项目会保留。要移除程序，请在退出后删除 EXE。",
            "清除数据并退出",
        );
        #[cfg(target_os = "macos")]
        let (title, description, confirm) = (
            "卸载 Codex Switch？",
            "卸载会永久删除 Codex Switch 的所有本地数据。",
            "卸载并清除数据",
        );
        let view = cx.weak_entity();
        w.open_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title(title)
                .child(description)
                .button_props(DialogButtonProps::default().cancel_text("取消"))
                // Only an explicit click may uninstall. Enter dismisses the dialog.
                .footer(move |_, cancel, window, cx| {
                    let view = view.clone();
                    let uninstall = Button::new("uninstall").danger().label(confirm).on_click(
                        move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = view.update(cx, |v, cx| v.dispatch(Cmd::Uninstall, w, cx));
                        },
                    );
                    vec![cancel(window, cx), uninstall.into_any_element()]
                })
        });
    }

    pub(super) fn uninstall(&mut self, w: &Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        if let Err(message) = uninstall::check_bundle() {
            self.show_timed_notice(message, true, cx);
            return;
        }
        self.busy = true;
        cx.set_global(Uninstalling);
        let client = self.client.clone();
        let window = w.window_handle();
        cx.spawn(async move |_, cx| {
            client.shutdown().await;
            let result = cx
                .background_executor()
                .spawn(async {
                    #[cfg(target_os = "macos")]
                    {
                        objc2::rc::autoreleasepool(|_| uninstall::start())
                    }
                    #[cfg(windows)]
                    {
                        codex_switch::service::cleanup_for_uninstall()
                            .map_err(|error| error.message())
                    }
                })
                .await;
            if let Err(message) = result
                && let Ok(answer) = cx.update_window(window, |_, w, cx| {
                    super::tray::visible(true, w, cx);
                    w.prompt(
                        PromptLevel::Critical,
                        if cfg!(windows) {
                            "清理未完成"
                        } else {
                            "卸载未完成"
                        },
                        Some(message),
                        &["退出"],
                        cx,
                    )
                })
            {
                let _ = answer.await;
            }
            // The worker is closed even on a partial failure. Do not recreate
            // the store until the user explicitly launches the app again.
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    }
}
