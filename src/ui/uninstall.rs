use super::{Cmd, Manager};
use codex_switch::platform::uninstall;
use gpui::{prelude::*, *};
use gpui_component::{
    WindowExt,
    button::{Button, ButtonVariants},
    dialog::DialogButtonProps,
};

#[cfg(target_os = "macos")]
pub(super) struct Uninstalling;
#[cfg(target_os = "macos")]
impl Global for Uninstalling {}

impl Manager {
    pub(super) fn confirm_uninstall(&self, w: &mut Window, cx: &mut Context<Self>) {
        let view = cx.weak_entity();
        w.open_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title("卸载 Codex Switch？")
                .child("卸载会永久删除 Codex Switch 的所有本地数据。")
                .button_props(DialogButtonProps::default().cancel_text("取消"))
                // Only an explicit click may uninstall. Enter dismisses the dialog.
                .footer(move |_, cancel, window, cx| {
                    let view = view.clone();
                    let uninstall = Button::new("uninstall")
                        .danger()
                        .label("卸载并清除数据")
                        .on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = view.update(cx, |v, cx| v.dispatch(Cmd::Uninstall, w, cx));
                        });
                    vec![cancel(window, cx), uninstall.into_any_element()]
                })
        });
    }

    #[cfg(windows)]
    pub(super) fn uninstall(&mut self, _: &Window, cx: &mut Context<Self>) {
        // Only the MSI commit action may delete data. The user can still cancel.
        match uninstall::start() {
            Ok(()) => {
                self.busy = true;
                super::window::quit(self.client.clone(), cx);
            }
            Err(message) => self.show_timed_notice(message, true, cx),
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn uninstall(&mut self, w: &Window, cx: &mut Context<Self>) {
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
                .spawn(async { objc2::rc::autoreleasepool(|_| uninstall::start()) })
                .await;
            if let Err(message) = result
                && let Ok(answer) = cx.update_window(window, |_, w, cx| {
                    super::tray::visible(true, w, cx);
                    w.prompt(
                        PromptLevel::Critical,
                        "卸载未完成",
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
