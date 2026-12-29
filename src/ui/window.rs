//! GPUI application and native window lifetime.
use super::{Manager, art, shortcuts};
use codex_switch::{
    model::Query,
    service::{Client, Job},
};
use gpui::*;
use gpui_component::{Root, Theme, ThemeMode};
use std::path::PathBuf;

actions!(manager, [Exit]);

// GPUI gives on_app_quit only 100 ms. For application-initiated exits,
// keep the event loop alive until the worker finishes any accepted writes.
pub(super) fn quit(client: Client, cx: &mut App) {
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
        let (client, replies) = Client::connect(parent);
        let initial = client.submit(Job::List, &Query::default());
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
        Theme::change(ThemeMode::Light, None, cx);
        let exit = client.clone();
        cx.on_action(move |_: &Exit, cx| quit(exit.clone(), cx));
        cx.bind_keys([KeyBinding::new("cmd-q", Exit, None)]);
        let navigation = shortcuts(cx);
        cx.set_menus(vec![
            Menu {
                name: "Codex Switch".into(),
                items: vec![MenuItem::action("退出 Codex Switch", Exit)],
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
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(890.), px(580.))),
                ..Default::default()
            },
            move |window, cx| {
                let view = cx.new(|cx| Manager::new(client, replies, initial, preview, window, cx));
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
