use async_channel::Receiver;
use codex_switch::service::Snapshot;
use gpui::{App, Window};
use std::sync::Arc;
use tray_icon::{
    MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

#[derive(Clone)]
pub(super) enum Event {
    Toggle,
    #[cfg(target_os = "macos")]
    Hide,
    Accounts,
    AddAccount,
    Uninstall,
    Exit,
    Account(String),
}

impl Event {
    fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "open" => Self::Accounts,
            "add" => Self::AddAccount,
            #[cfg(windows)]
            "uninstall" => Self::Uninstall,
            "exit" => Self::Exit,
            _ => Self::Account(id.strip_prefix("switch/")?.to_owned()),
        })
    }
}

pub(super) fn events() -> (async_channel::Sender<Event>, Receiver<Event>) {
    let (tx, rx) = async_channel::bounded(8);
    let menu = tx.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        if let Some(event) = Event::from_id(&e.id.0) {
            let _ = menu.try_send(event);
        }
    })));
    let commands = tx.clone();
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if matches!(
            e,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = tx.try_send(Event::Toggle);
        }
    }));
    (commands, rx)
}

pub(super) struct Tray {
    icon: TrayIcon,
    #[cfg(windows)]
    appearance: super::windows_icons::TrayAppearance,
}

#[cfg(windows)]
const TOOLTIP: &str = "Codex Switch";

// Explorer may not provide coordinates for a collapsed overflow icon. A
// successful NIM_MODIFY on the same icon also confirms registration.
#[cfg(any(windows, test))]
fn registered(has_rect: bool, refresh_tooltip: impl FnOnce() -> bool) -> bool {
    has_rect || refresh_tooltip()
}

#[cfg(windows)]
fn windows_registered(icon: &TrayIcon) -> bool {
    registered(icon.rect().is_some(), || {
        icon.set_tooltip(Some(TOOLTIP)).is_ok()
    })
}

// Called both before hiding and on the timer. Never hide behind a replacement
// until the shell has confirmed it, even if the builder returned success.
fn check_or_rebuild<T>(
    current: &mut Option<T>,
    reachable: impl FnOnce(&mut T) -> bool,
    rebuild: impl FnOnce() -> Option<T>,
) -> bool {
    if !current.as_mut().is_some_and(reachable) {
        // Release the old native window before registering its replacement.
        *current = None;
        *current = rebuild();
    }
    current.is_some()
}

#[cfg(windows)]
pub(super) fn maintain(current: &mut Option<Tray>, data: &Snapshot) -> bool {
    check_or_rebuild(
        current,
        |tray| {
            tray.appearance.refresh(&tray.icon);
            windows_registered(&tray.icon)
        },
        || update(None, data),
    )
}

#[cfg(target_os = "macos")]
pub(super) fn maintain(current: &mut Option<Tray>, _: &Snapshot) -> bool {
    check_or_rebuild(current, |tray| tray.icon.rect().is_some(), || None)
}

fn entries(data: &Snapshot) -> impl Iterator<Item = (&str, &str, bool)> {
    data.menu
        .iter()
        .filter(|a| a.slot.is_some())
        .map(|a| (a.id.as_str(), a.display_name(), data.is_current(a)))
}

pub(super) fn changed(previous: &Snapshot, next: &Snapshot) -> bool {
    !entries(previous).eq(entries(next))
}

// Keep account commands as plain menu items. CheckMenuItem would toggle on
// click, before the worker has confirmed the switch, even on a failed switch.
#[cfg(target_os = "macos")]
fn configure_account_items(icon: &TrayIcon, data: &Snapshot, first_account: usize) {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let Some(menu) = icon.ns_status_item().and_then(|item| item.menu(mtm)) else {
        return;
    };
    for (index, (_, name, current)) in entries(data).enumerate() {
        if let Some(item) = menu.itemAtIndex((first_account + index) as isize) {
            item.setToolTip(Some(&objc2_foundation::NSString::from_str(name)));
            if current {
                item.setState(objc2_app_kit::NSControlStateValueOn);
            }
        }
    }
}

pub(super) fn update(current: Option<Tray>, data: &Snapshot) -> Option<Tray> {
    build(current, data)
        .inspect_err(|error| eprintln!("无法创建系统托盘：{error}"))
        .ok()
}

fn build(current: Option<Tray>, data: &Snapshot) -> anyhow::Result<Tray> {
    let menu = Menu::new();
    let item = |key: &str, title: &str| menu.append(&MenuItem::with_id(key, title, true, None));
    item("add", "新增账号")?;
    menu.append(&PredefinedMenuItem::separator())?;
    #[cfg(target_os = "macos")]
    let first_account = menu.items().len();
    let mut accounts = entries(data).peekable();
    if accounts.peek().is_some() {
        for (id, name, current) in accounts {
            let title = if cfg!(windows) {
                let prefix = if current { "✓  " } else { "" };
                std::borrow::Cow::Owned(format!("{prefix}{}", name.replace('&', "&&")))
            } else {
                std::borrow::Cow::Borrowed(name)
            };
            item(&format!("switch/{id}"), &title)?;
        }
        menu.append(&PredefinedMenuItem::separator())?;
    }
    item("open", "打开主窗口")?;
    menu.append(&PredefinedMenuItem::separator())?;
    #[cfg(windows)]
    item("uninstall", super::uninstall::MENU_LABEL)?;
    item("exit", "退出")?;
    if let Some(tray) = current {
        tray.icon.set_menu(Some(Box::new(menu)));
        #[cfg(target_os = "macos")]
        configure_account_items(&tray.icon, data, first_account);
        return Ok(tray);
    }
    let builder = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false);
    #[cfg(windows)]
    let appearance = super::windows_icons::TrayAppearance::current();
    #[cfg(windows)]
    let builder = builder.with_tooltip(TOOLTIP).with_icon(appearance.load()?);
    let icon = builder.build()?;
    #[cfg(windows)]
    anyhow::ensure!(windows_registered(&icon), "Windows 未确认托盘图标注册");
    #[cfg(target_os = "macos")]
    {
        super::mac_icons::install_status(&icon)?;
        configure_account_items(&icon, data, first_account);
    }
    Ok(Tray {
        icon,
        #[cfg(windows)]
        appearance,
    })
}

pub(super) fn visible(show: bool, window: &Window, cx: &App) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_RESTORE, ShowWindow};
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(win) = handle.as_raw()
        {
            // SAFETY: GPUI lends a live HWND on the window thread for this call.
            unsafe {
                ShowWindow(win.hwnd.get() as _, if show { SW_RESTORE } else { SW_HIDE });
            }
        }
    }
    #[cfg(target_os = "macos")]
    if !show {
        cx.hide();
    }
    if show {
        cx.activate(true);
        window.activate_window();
    }
}

#[cfg(test)]
mod tests {
    use super::Event;

    #[test]
    fn windows_checks_registration_before_discarding_an_overflow_icon() {
        assert!(super::registered(true, || panic!(
            "visible icon needs no update"
        )));
        assert!(super::registered(false, || true));
        assert!(!super::registered(false, || false));
    }

    #[test]
    fn tray_recovers_after_shell_loss_without_replacing_healthy_icons() {
        use super::check_or_rebuild;
        let mut icon = Some(1);
        assert!(check_or_rebuild(
            &mut icon,
            |_| true,
            || panic!("already registered")
        ));
        assert!(!check_or_rebuild(&mut icon, |_| false, || None));
        assert_eq!(icon, None);
        assert!(check_or_rebuild(&mut icon, |_| unreachable!(), || Some(2)));
        assert_eq!(icon, Some(2));
        assert!(check_or_rebuild(&mut icon, |_| false, || Some(3)));
        assert_eq!(icon, Some(3));
    }

    #[cfg(debug_assertions)]
    #[test]
    fn checkmark_follows_the_current_account_even_when_order_is_unchanged() {
        use super::{Snapshot, changed, entries};
        let dir = codex_switch::service::preview().unwrap();
        let db = codex_switch::store::Store::open(dir.path()).unwrap();
        let (mut menu, _) = db.list(&Default::default()).unwrap();
        menu[0].slot = None;
        menu[1].opened = Some(1);
        menu[2].opened = Some(2);
        let previous = Snapshot {
            current_slot: menu[1].slot,
            menu: menu.clone(),
            ..Default::default()
        };
        let mut next = Snapshot {
            current_slot: menu[2].slot,
            menu,
            ..Default::default()
        };
        let marked = |data: &Snapshot| entries(data).position(|(_, _, active)| active);
        assert_eq!(marked(&previous), Some(0));
        assert!(changed(&previous, &next));
        assert_eq!(marked(&next), Some(1));
        next.pending = true;
        assert_eq!(marked(&next), None);
    }

    #[test]
    fn tray_routes_saved_accounts_and_menu_commands() {
        for id in ["default", "close"] {
            assert!(Event::from_id(id).is_none());
        }
        assert!(matches!(
            Event::from_id("switch/account-1"),
            Some(Event::Account(id)) if id == "account-1"
        ));
        assert!(matches!(Event::from_id("open"), Some(Event::Accounts)));
        assert!(matches!(Event::from_id("add"), Some(Event::AddAccount)));
        #[cfg(target_os = "macos")]
        assert!(Event::from_id("uninstall").is_none());
        #[cfg(windows)]
        assert!(matches!(
            Event::from_id("uninstall"),
            Some(Event::Uninstall)
        ));
        assert!(matches!(Event::from_id("exit"), Some(Event::Exit)));
    }
}
