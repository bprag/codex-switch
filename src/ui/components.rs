use super::{Cmd, Manager};
use gpui::{prelude::*, *};
use gpui_component::{ActiveTheme, Icon, Theme, spinner::Spinner, tooltip::Tooltip};

pub(super) enum Tone {
    Normal,
    Primary,
    Danger,
}

pub(super) fn spinner(t: &Theme) -> Spinner {
    Spinner::new()
        .icon(Icon::empty().path("loader"))
        .color(t.link)
}

pub(super) fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub(super) fn col() -> Div {
    div().flex().flex_col()
}
pub(super) fn icon(path: &'static str, n: f32, color: Hsla) -> Svg {
    svg().path(path).size(px(n)).text_color(color).flex_none()
}
pub(super) struct TypeStyle {
    pub size: f32,
    pub height: f32,
}

pub(super) const CAPTION: TypeStyle = TypeStyle {
    size: 12.,
    height: 16.,
};
pub(super) const BODY: TypeStyle = TypeStyle {
    size: 14.,
    height: 20.,
};
pub(super) const HEADING: TypeStyle = TypeStyle {
    size: 16.,
    height: 22.,
};
pub(super) const TITLE: TypeStyle = TypeStyle {
    size: 20.,
    height: 26.,
};

fn text(s: impl Into<SharedString>, style: TypeStyle) -> Div {
    div()
        .text_size(px(style.size))
        .line_height(px(style.height))
        .child(s.into())
}

pub(super) fn label(s: impl Into<SharedString>, style: TypeStyle, color: Hsla) -> Div {
    text(s, style).text_color(color)
}
pub(super) fn bold(s: impl Into<SharedString>, style: TypeStyle) -> Div {
    text(s, style).font_weight(FontWeight::SEMIBOLD)
}
pub(super) fn panel(t: &Theme) -> Div {
    col()
        .bg(t.background)
        .border_1()
        .border_color(t.border)
        .rounded(t.radius_lg)
        .p_5()
        .gap_4()
}
pub(super) fn pair(title: &'static str, value: impl Into<SharedString>, t: &Theme) -> Div {
    row()
        .gap_4()
        .child(
            label(title, BODY, t.muted_foreground)
                .w(px(128.))
                .flex_none(),
        )
        .child(label(value, BODY, t.foreground).flex_1().truncate())
}
pub(super) fn avatar(name: &str, t: &Theme) -> Div {
    row()
        .size(px(40.))
        .flex_none()
        .rounded_full()
        .justify_center()
        .bg(t.accent)
        .child(
            label(
                name.chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string(),
                HEADING,
                t.link,
            )
            .font_weight(FontWeight::SEMIBOLD),
        )
}

impl Manager {
    pub(super) fn button(
        &self,
        title: impl Into<SharedString>,
        glyph: &'static str,
        tone: Tone,
        cmd: Cmd,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let t = cx.theme();
        let title = title.into();
        let (bg, hover, color, border) = match tone {
            Tone::Primary => (t.primary, t.primary_hover, t.primary_foreground, t.primary),
            Tone::Danger => (t.danger, t.danger_hover, t.danger_foreground, t.danger),
            Tone::Normal => (t.background, t.secondary_hover, t.foreground, t.border),
        };
        let id = match &cmd {
            Cmd::Go(_) => glyph.to_string(),
            _ => title.to_string(),
        };
        let icon_only = matches!(cmd, Cmd::Login);
        let button = row()
            .id(SharedString::from(id))
            .flex_none()
            .h(px(35.))
            .when(icon_only, |d| {
                let hint = title.clone();
                d.w(px(35.))
                    .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
            })
            .when(!icon_only, |d| d.px_3())
            .gap_2()
            .rounded(t.radius)
            .justify_center()
            .border_1()
            .border_color(border)
            .bg(bg);
        if icon_only && (self.starting_login || self.data.logging_in) {
            return button.when(!self.hidden, |d| d.child(spinner(t).color(color)));
        }
        let button = button
            .when(!glyph.is_empty(), |d| d.child(icon(glyph, 16., color)))
            .when(!icon_only && !title.is_empty(), |d| {
                d.child(label(title, BODY, color).font_weight(FontWeight::MEDIUM))
            });
        if self.active_switch.is_some() && icon_only {
            return button.opacity(0.5);
        }
        button
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_click(cx.listener(move |view, _, w, cx| view.dispatch(cmd.clone(), w, cx)))
    }
}
