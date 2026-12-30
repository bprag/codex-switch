//! Keep the user's choice separate from the effective GPUI light/dark mode.
use super::{Manager, components::*};
use ThemePreference::{Dark, Light, System};
use codex_switch::{model::ThemePreference, service::Job};
use gpui::{prelude::*, *};
use gpui_component::{ActiveTheme, Theme, ThemeMode, tooltip::Tooltip};
#[cfg(windows)]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

fn mode(choice: ThemePreference, system: WindowAppearance) -> ThemeMode {
    match choice {
        System => system.into(),
        Light => ThemeMode::Light,
        Dark => ThemeMode::Dark,
    }
}

fn apply(mode: ThemeMode, window: &mut Window, cx: &mut App) {
    Theme::change(mode, Some(window), cx);
    let t = Theme::global_mut(cx);
    t.font_family = ".SystemUIFont".into();
    let dark = mode.is_dark();
    let color = |light, night| Hsla::from(rgb(if dark { night } else { light }));
    #[cfg(target_os = "macos")]
    {
        t.radius = px(8.);
        t.radius_lg = px(13.);
    }
    #[cfg(windows)]
    {
        t.radius = px(4.);
        t.radius_lg = px(8.);
    }

    // Cards and dialogs sit one level above the window canvas.
    t.muted = color(0xf6f6f6, 0x141414);
    t.background = color(0xffffff, 0x202020);
    t.foreground = color(0x191919, 0xf5f5f5);
    t.muted_foreground = color(0x606060, 0xb3b3b3);
    t.border = color(0xe3e3e3, 0x383838);
    t.input = color(0xcacaca, 0x525252);
    t.secondary = t.background;
    t.secondary_foreground = t.foreground;
    t.secondary_hover = color(0xf2f2f2, 0x2d2d2d);
    t.secondary_active = color(0xe8e8e8, 0x393939);

    // Solid actions and inline accents need different contrast on dark surfaces.
    t.primary = color(0x1f1f1f, 0xefefef);
    t.primary_hover = color(0x363636, 0xdadada);
    t.primary_active = color(0x0a0a0a, 0xc8c8c8);
    t.primary_foreground = color(0xffffff, 0x171717);
    t.link = color(0x343434, 0xe0e0e0);
    t.link_hover = color(0x1a1a1a, 0xf5f5f5);
    t.link_active = color(0x000000, 0xffffff);
    t.accent = color(0xededed, 0x353535);
    t.accent_foreground = t.link;
    t.ring = t.link;
    t.caret = t.link;
    t.selection = t.link.opacity(0.22);

    t.danger = color(0xbc2945, 0xff909e);
    t.danger_hover = color(0xa8203c, 0xffa7b2);
    t.danger_active = color(0x901932, 0xff8190);
    t.danger_foreground = color(0xffffff, 0x340e18);
    t.warning = color(0x955400, 0xffbf69);

    t.popover = t.background;
    t.popover_foreground = t.foreground;
    t.list = t.background;
    t.list_hover = t.secondary_hover;
    t.list_active = t.accent;
    t.list_active_border = t.link;
    t.overlay = color(0x000000, 0x000000).opacity(if dark { 0.64 } else { 0.32 });
    t.title_bar = t.muted;
    t.title_bar_border = t.border;
    t.window_border = t.border;
}

#[cfg(target_os = "macos")]
fn titlebar(choice: ThemePreference, window: &Window, cx: &mut App) {
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    };
    if let Some(native) = super::window::native_window(window) {
        // Let AppKit send appearance notifications outside the current GPUI update.
        cx.spawn(async move |_| {
            let appearance = match choice {
                System => None,
                Light => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua }),
                Dark => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }),
            };
            native.setAppearance(appearance.as_deref());
        })
        .detach();
    }
}

#[cfg(windows)]
fn titlebar(window: &Window, mode: ThemeMode) {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    if let Ok(handle) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        let enabled = i32::from(mode.is_dark());
        // SAFETY: GPUI owns the live HWND and DWM reads one BOOL synchronously.
        unsafe {
            DwmSetWindowAttribute(
                handle.hwnd.get() as _,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&raw const enabled).cast(),
                size_of::<i32>() as u32,
            );
        }
    }
}

impl Manager {
    pub(super) fn apply_theme(&self, window: &mut Window, cx: &mut App) {
        // The application appearance remains independent of an NSWindow override.
        let effective = mode(self.theme, cx.window_appearance());
        apply(effective, window, cx);
        #[cfg(target_os = "macos")]
        titlebar(self.theme, window, cx);
        #[cfg(windows)]
        titlebar(window, effective);
    }

    pub(super) fn appearance_changed(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.theme == System {
            apply(window.appearance().into(), window, cx);
            cx.notify();
        }
        // GPUI resets DWM after its appearance callback, including in manual mode.
        #[cfg(windows)]
        if self.theme != System {
            window.on_next_frame(|w, cx| titlebar(w, cx.theme().mode));
            window.refresh();
        }
    }

    pub(super) fn theme_save_failed(&mut self, cx: &mut Context<Self>) {
        self.notice
            .get_or_insert(("主题已切换，但未能保存设置。", true));
        cx.notify();
    }

    pub(super) fn theme_selector(&self, cx: &Context<Self>) -> Div {
        let t = cx.theme();
        let mut group = row()
            .flex_none()
            .p(px(3.))
            .gap(px(2.))
            .rounded(t.radius)
            .bg(t.secondary_active);
        for (choice, title, glyph) in [
            (Light, "亮色", "sun"),
            (Dark, "暗色", "moon"),
            (System, "跟随系统", "monitor"),
        ] {
            let selected = self.theme == choice;
            let hover = t.background.opacity(0.55);
            group = group.child(
                row()
                    .id(title)
                    .h(px(30.))
                    .w(px(34.))
                    .justify_center()
                    .tooltip(move |w, cx| Tooltip::new(title).build(w, cx))
                    .rounded(t.radius - px(1.))
                    .when(selected, |d| d.bg(t.background).shadow_sm())
                    .when(!selected, |d| {
                        d.cursor_pointer()
                            .hover(move |s| s.bg(hover))
                            .on_click(cx.listener(move |view, _, w, cx| {
                                view.theme = choice;
                                view.apply_theme(w, cx);
                                if view
                                    .client
                                    .submit(Job::SaveTheme(choice), &view.query)
                                    .is_err()
                                {
                                    view.theme_save_failed(cx);
                                } else {
                                    cx.notify();
                                }
                            }))
                    })
                    .child(icon(
                        glyph,
                        17.,
                        if selected { t.link } else { t.muted_foreground },
                    )),
            );
        }
        group
    }
}

#[cfg(test)]
mod tests {
    use super::{Dark, Light, System, ThemeMode, WindowAppearance, mode};

    #[test]
    fn only_system_follows_appearance_changes() {
        for (appearance, expected) in [
            (WindowAppearance::Light, ThemeMode::Light),
            (WindowAppearance::Dark, ThemeMode::Dark),
            (WindowAppearance::VibrantLight, ThemeMode::Light),
            (WindowAppearance::VibrantDark, ThemeMode::Dark),
        ] {
            assert_eq!(mode(System, appearance), expected);
            assert_eq!(mode(Light, appearance), ThemeMode::Light);
            assert_eq!(mode(Dark, appearance), ThemeMode::Dark);
        }
    }
}
