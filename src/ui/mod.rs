//! Window state and subscriptions. Rendering and command dispatch live in separate modules.
mod account_actions;
mod accounts;
mod art;
mod components;
mod controller;
#[cfg(target_os = "macos")]
mod mac_icons;
mod render;
mod tray;
mod usage;
mod window;
#[cfg(windows)]
mod windows_icons;

use codex_switch::{
    model::{Account, Query, Slot},
    service::{Client, Job, Reply, Snapshot},
};
use gpui::*;
use gpui_component::input::{InputEvent, InputState};

pub(crate) use window::run;

actions!(manager, [Accounts, AddAccount]);

fn shortcuts(cx: &mut App) -> Menu {
    let key = if cfg!(windows) { "ctrl" } else { "cmd" };
    cx.bind_keys([
        KeyBinding::new(&format!("{key}-1"), Accounts, None),
        KeyBinding::new(&format!("{key}-n"), AddAccount, None),
    ]);
    Menu {
        name: "窗口".into(),
        items: vec![
            MenuItem::action("账号管理", Accounts),
            MenuItem::separator(),
            MenuItem::action("新增账号", AddAccount),
        ],
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Accounts,
    Remark,
    Delete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenMode {
    Switch,
    Login,
    Tray,
}

#[derive(Clone)]
enum Cmd {
    Go(Page),
    Login,
    CancelLogin,
    Open(Slot, OpenMode),
    CancelOpen,
    Select(String, Page),
    Change,
    Remove,
    Page(usize),
    Exit,
    Dismiss,
}

struct Manager {
    client: Client,
    data: Box<Snapshot>,
    query: Query,
    page: Page,
    search: Entity<InputState>,
    remark: Entity<InputState>,
    selected: Option<Account>,
    tray: Option<tray::Tray>,
    hidden: bool,
    busy: bool,
    trace: codex_switch::perf::Trace,
    active_switch: Option<(Slot, OpenMode)>,
    switch_guard: Option<crossbeam_channel::Sender<std::convert::Infallible>>,
    operation_poll: Option<Task<()>>,
    tray_watch: Option<Task<()>>,
    usage: usage::UsageList,
    _listeners: [Task<()>; 2],
    _subscriptions: [Subscription; 2],
    dirty: bool,
    notice: Option<(&'static str, bool)>,
    preview: bool,
}

impl Manager {
    fn switch_target(&self) -> Option<Slot> {
        self.active_switch.map(|(slot, _)| slot)
    }

    fn new(
        client: Client,
        replies: async_channel::Receiver<Reply>,
        initial: switch_core::Result<()>,
        preview: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(windows)]
        {
            let mut icons = windows_icons::WindowIcons::default();
            icons.update(window);
            cx.observe_window_bounds(window, move |_, w, _| icons.update(w))
                .detach();
        }
        let activation = cx.observe_window_activation(window, |view, w, cx| {
            if w.is_window_active() && view.hidden {
                view.hidden = false;
                view.watch_tray(w, cx);
                view.refresh_usage(None, cx);
                cx.notify();
            }
        });
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索邮箱、昵称或备注"));
        let input_events = cx.subscribe(&search, |view, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = input.read(cx).text().to_string();
                if view.query.search == value {
                    return;
                }
                view.query.search = value;
                view.query.page = 0;
                view.send(Job::List, cx);
            }
        });
        let remark =
            cx.new(|cx| InputState::new(window, cx).placeholder("设置备注，最多 80 个字符"));
        let (menu, events) = tray::events();
        fn bind<A: gpui::Action>(
            cx: &mut App,
            menu: &async_channel::Sender<tray::Event>,
            event: tray::Event,
        ) {
            let menu = menu.clone();
            cx.on_action(move |_: &A, _| {
                let _ = menu.try_send(event.clone());
            });
        }
        bind::<Accounts>(cx, &menu, tray::Event::Accounts);
        bind::<AddAccount>(cx, &menu, tray::Event::AddFromWindow);
        let first = replies.try_recv().ok();
        let responses = cx.spawn_in(window, async move |this, cx| {
            while let Ok(reply) = replies.recv().await {
                if this
                    .update_in(cx, |view, w, cx| view.receive(reply, w, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let actions = cx.spawn_in(window, async move |this, cx| {
            while let Ok(action) = events.recv().await {
                if this
                    .update_in(cx, |view, w, cx| view.menu(action, w, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |w, cx| {
            this.update(cx, |view, cx| {
                if view.tray.is_some() {
                    view.show(false, w, cx);
                    false
                } else {
                    true
                }
            })
            .unwrap_or(true)
        });
        let mut view = Self {
            client,
            data: Box::default(),
            query: Query::default(),
            page: Page::Accounts,
            search,
            remark,
            selected: None,
            tray: None,
            hidden: false,
            busy: initial.is_ok(),
            trace: Default::default(),
            active_switch: None,
            switch_guard: None,
            operation_poll: None,
            tray_watch: None,
            usage: usage::UsageList::new(cx),
            _listeners: [responses, actions],
            _subscriptions: [activation, input_events],
            dirty: false,
            notice: initial.err().map(|e| (e.message(), true)),
            preview,
        };
        if let Some(reply) = first {
            view.receive(reply, window, cx);
        }
        view
    }
}
