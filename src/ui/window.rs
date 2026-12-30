//! GPUI application and native window lifetime.
use super::{Manager, Uninstall, art, shortcuts};
use codex_switch::{
    model::Query,
    service::{Client, Job},
};
use gpui::*;
use gpui_component::Root;
use std::path::PathBuf;

actions!(manager, [Exit]);

#[cfg(target_os = "macos")]
pub(super) fn native_window(
    window: &Window,
) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    // SAFETY: GPUI lends the live NSView on the main thread.
    let view = unsafe { handle.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
    view.window()
}

#[cfg(target_os = "macos")]
pub(super) fn titlebar_inset(window: &Window) -> Pixels {
    if let Some(native) = native_window(window) {
        // The canvas extends behind the titlebar, but controls must stay below it.
        let layout = native.contentLayoutRect();
        return (window.viewport_size().height - px((layout.origin.y + layout.size.height) as f32))
            .max(px(0.));
    }
    px(0.)
}

// GPUI gives on_app_quit only 100 ms. For application-initiated exits,
// keep the event loop alive until the worker finishes any accepted writes.
pub(super) fn quit(client: Client, cx: &mut App) {
    if cx.has_global::<super::uninstall::Uninstalling>() {
        return;
    }
    cx.spawn(async move |cx| {
        client.shutdown().await;
        let _ = cx.update(|cx| cx.quit());
    })
    .detach();
}

pub(crate) fn run(parent: PathBuf, preview: bool) {
    let app = Application::new().with_assets(art::Assets);
    app.on_reopen(|cx| {
        cx.activate(true);
        for window in cx.windows() {
            let _ = window.update(cx, |_, w, _| w.activate_window());
        }
    });
    app.run(move |cx| {
        // Overlap the initial snapshot with component and native window setup.
        let theme = codex_switch::service::load_theme(&parent);
        let (client, replies) = Client::connect(parent);
        let initial = client.submit(
            if preview { Job::List } else { Job::InitialList },
            &Query::default(),
        );
        // The last window may have been released before App::shutdown.
        let shutdown = client.clone();
        cx.on_app_quit(move |_| {
            let client = shutdown.clone();
            async move { client.shutdown().await }
        })
        .detach();
        #[cfg(all(target_os = "macos", debug_assertions))]
        super::mac_icons::debug_dock();
        gpui_component::init(cx);
        let exit = client.clone();
        cx.on_action(move |_: &Exit, cx| quit(exit.clone(), cx));
        cx.bind_keys([KeyBinding::new(
            if cfg!(windows) { "ctrl-q" } else { "cmd-q" },
            Exit,
            None,
        )]);
        #[cfg(target_os = "macos")]
        cx.bind_keys([KeyBinding::new("cmd-h", super::Hide, None)]);
        let navigation = shortcuts(cx);
        cx.set_menus(vec![
            Menu {
                name: "Codex Switch".into(),
                items: vec![
                    MenuItem::action(super::uninstall::MENU_LABEL, Uninstall),
                    MenuItem::separator(),
                    #[cfg(target_os = "macos")]
                    MenuItem::action("隐藏 Codex Switch", super::Hide),
                    #[cfg(target_os = "macos")]
                    MenuItem::separator(),
                    MenuItem::action("退出", Exit),
                ],
            },
            navigation,
        ]);
        let last_window = client.clone();
        cx.on_window_closed(move |cx| {
            if cx.windows().is_empty() {
                quit(last_window.clone(), cx)
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1000.), px(680.)), cx);
        let opened = cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("正在载入 · Codex Switch".into()),
                    appears_transparent: cfg!(target_os = "macos"),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(890.), px(580.))),
                ..Default::default()
            },
            move |window, cx| {
                // GPUI hides the native title when enabling a transparent titlebar.
                #[cfg(target_os = "macos")]
                if let Some(native) = native_window(window) {
                    native.setTitleVisibility(objc2_app_kit::NSWindowTitleVisibility::Visible);
                }
                let view =
                    cx.new(|cx| Manager::new(client, replies, initial, preview, theme, window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            },
        );
        if opened.is_err() {
            eprintln!("无法创建管理器窗口");
            cx.quit();
        }
        cx.activate(true);
    });
}
