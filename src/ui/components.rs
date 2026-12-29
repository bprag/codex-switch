use super::{Cmd, Manager};
use gpui::{prelude::*, *};
use gpui_component::{Icon, spinner::Spinner};

pub(super) const ORBIT: u32 = 0x181818;
pub(super) const INK: u32 = 0x212635;
pub(super) const GRAY: u32 = 0x687183;
pub(super) const LINE: u32 = 0xe4e7ef;
pub(super) const BLUE: u32 = 0x4d52d8;
pub(super) const TINT: u32 = 0xededff;
pub(super) const SNOW: u32 = 0xf7f8fb;
pub(super) const WHITE: u32 = 0xffffff;
pub(super) const RED: u32 = 0xb83d40;

pub(super) fn spinner() -> Spinner {
    Spinner::new()
        .icon(Icon::empty().path("loader"))
        .color(rgb(BLUE).into())
}

pub(super) fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub(super) fn col() -> Div {
    div().flex().flex_col()
}
pub(super) fn icon(path: &'static str, n: f32, color: u32) -> Svg {
    svg()
        .path(path)
        .size(px(n))
        .text_color(rgb(color))
        .flex_none()
}
pub(super) fn label(s: impl Into<SharedString>, n: f32, color: u32) -> Div {
    div()
        .text_size(px(n))
        .text_color(rgb(color))
        .child(s.into())
}
pub(super) fn bold(s: impl Into<SharedString>, n: f32) -> Div {
    label(s, n, INK).font_weight(FontWeight::SEMIBOLD)
}
pub(super) fn panel() -> Div {
    col()
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(LINE))
        .rounded(px(13.))
        .p_5()
        .gap_4()
}
pub(super) fn shown(value: &str) -> String {
    if value.is_empty() {
        "未提供".into()
    } else {
        value.into()
    }
}
pub(super) fn pair(title: &'static str, value: impl Into<SharedString>) -> Div {
    row()
        .gap_4()
        .child(label(title, 14., GRAY).w(px(128.)).flex_none())
        .child(label(value, 14., INK).flex_1().truncate())
}
pub(super) fn avatar(name: &str) -> Div {
    row()
        .size(px(40.))
        .flex_none()
        .rounded_full()
        .justify_center()
        .bg(rgb(TINT))
        .child(
            label(
                name.chars()
                    .next()
                    .unwrap_or('?')
                    .to_uppercase()
                    .to_string(),
                16.,
                BLUE,
            )
            .font_weight(FontWeight::SEMIBOLD),
        )
}

impl Manager {
    pub(super) fn button(
        &self,
        title: impl Into<SharedString>,
        glyph: &'static str,
        tone: u32,
        cmd: Cmd,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let title = title.into();
        let fill = matches!(tone, BLUE | RED);
        let color = if fill { WHITE } else { tone };
        let id = match &cmd {
            Cmd::Open(slot, _) => format!("{title}{}", slot.key()),
            Cmd::Go(_) | Cmd::Dismiss => glyph.to_string(),
            _ => title.to_string(),
        };
        let button = row()
            .id(SharedString::from(id))
            .flex_none()
            .h(px(35.))
            .when(matches!(cmd, Cmd::Open(..)), |d| d.w(px(56.)))
            .px_3()
            .gap_2()
            .rounded(px(8.))
            .justify_center()
            .border_1()
            .border_color(rgb(if fill { tone } else { LINE }))
            .bg(rgb(if fill { tone } else { WHITE }));
        if let Cmd::Open(slot, _) = &cmd
            && self.switch_target() == Some(*slot)
        {
            return button.when(!self.hidden, |b| b.child(spinner()));
        }
        let button = button
            .when(!glyph.is_empty(), |d| d.child(icon(glyph, 16., color)))
            .when(!title.is_empty(), |d| {
                d.child(label(title, 13., color).font_weight(FontWeight::MEDIUM))
            });
        if self.active_switch.is_some() && matches!(cmd, Cmd::Open(..) | Cmd::Login) {
            return button.opacity(0.5);
        }
        button
            .cursor_pointer()
            .hover(move |s| {
                s.bg(rgb(match tone {
                    BLUE => 0x3b40bd,
                    RED => 0x992828,
                    _ => SNOW,
                }))
            })
            .on_click(cx.listener(move |view, _, w, cx| view.dispatch(cmd.clone(), w, cx)))
    }
}
