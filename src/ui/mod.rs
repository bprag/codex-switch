//! Window state and subscriptions. Rendering and command dispatch live in separate modules.
mod account_actions;
mod accounts;
mod art;
mod components;
mod controller;
#[cfg(target_os = "macos")]
mod mac_icons;
mod render;
mod theme;
mod tray;
mod uninstall;
mod usage;
mod window;
#[cfg(windows)]
mod windows_icons;

use codex_switch::{
    model::{Account, Query, Slot, ThemePreference},
    service::{Client, Job, Reply, Snapshot},
};
use gpui::*;
use gpui_component::input::{InputEvent, InputState};

pub(crate) use window::run;

actions!(manager, [Accounts, AddAccount, Uninstall]);
#[cfg(target_os = "macos")]
actions!(manager, [Hide]);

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
    Delete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpenMode {
    Switch,
    Tray,
}

#[derive(Clone)]
enum Cmd {
    Go(Page),
    Login,
    ConfirmUninstall,
    Uninstall,
    CancelLogin,
    Open(Slot, OpenMode),
    CancelOpen,
    SelectDelete(String),
    EditRemark(String),
    Change(String),
    Remove,
    Dismiss,
}

struct Manager {
    client: Client,
    data: Box<Snapshot>,
    query: Query,
    account_scroll: UniformListScrollHandle,
    visible_accounts: std::ops::Range<usize>,
    page: Page,
    theme: ThemePreference,
    search: Entity<InputState>,
    remark: Entity<InputState>,
    selected: Option<Account>,
    tray: Option<tray::Tray>,
    hidden: bool,
    starting_login: bool,
    notice_timer: Option<Task<()>>,
    busy: bool,
    refreshing_list: bool,
    trace: codex_switch::perf::Trace,
    active_switch: Option<(Slot, OpenMode)>,
    switch_guard: Option<crossbeam_channel::Sender<std::convert::Infallible>>,
    operation_poll: Option<Task<()>>,
    tray_watch: Option<Task<()>>,
    usage: usage::UsageList,
    _listeners: [Task<()>; 2],
    _subscriptions: [Subscription; 3],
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
        theme: ThemePreference,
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
        let appearance = cx.observe_window_appearance(window, |view, w, cx| {
            view.appearance_changed(w, cx);
        });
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
                view.account_scroll
                    .scroll_to_item_strict(0, ScrollStrategy::Top);
                view.send(Job::List, cx);
            }
        });
        let remark = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入备注，例如「工作账号」")
                .validate(|value, _| {
                    value.chars().count() <= 80 && !value.chars().any(char::is_control)
                })
        });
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
        bind::<AddAccount>(cx, &menu, tray::Event::AddAccount);
        bind::<Uninstall>(cx, &menu, tray::Event::Uninstall);
        #[cfg(target_os = "macos")]
        bind::<Hide>(cx, &menu, tray::Event::Hide);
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
            if cx.has_global::<uninstall::Uninstalling>() {
                return false;
            }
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
            account_scroll: UniformListScrollHandle::new(),
            visible_accounts: 0..0,
            page: Page::Accounts,
            theme,
            search,
            remark,
            selected: None,
            tray: None,
            hidden: false,
            starting_login: false,
            notice_timer: None,
            busy: initial.is_ok(),
            refreshing_list: false,
            trace: Default::default(),
            active_switch: None,
            switch_guard: None,
            operation_poll: None,
            tray_watch: None,
            usage: usage::UsageList::new(cx),
            _listeners: [responses, actions],
            _subscriptions: [activation, input_events, appearance],
            dirty: false,
            notice: initial.err().map(|e| (e.message(), true)),
            preview,
        };
        view.apply_theme(window, cx);
        if let Some(reply) = first {
            view.receive(reply, window, cx);
        }
        view
    }
}
