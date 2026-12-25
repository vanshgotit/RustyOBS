//! Reusable OBS-style dock containers and flat/control button builders.

use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, div, px, rgb,
};

use super::{StudioView, theme};

/// Creates an OBS-style dock container with a compact header bar.
pub(crate) fn dock_shell(title: &str, header_right: Option<AnyElement>) -> Div {
    let mut header = div()
        .flex()
        .items_center()
        .justify_between()
        .px(px(10.0))
        .py(px(5.0))
        .bg(rgb(theme::BG_DOCK_HEADER))
        .border_b_1()
        .border_color(rgb(theme::BORDER_SUBTLE))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(rgb(theme::TEXT_PRIMARY))
                .child(title.to_owned()),
        );

    if let Some(right) = header_right {
        header = header.child(right);
    }

    div()
        .flex()
        .flex_col()
        .bg(rgb(theme::BG_DOCK))
        .border_1()
        .border_color(rgb(theme::BORDER_SUBTLE))
        .rounded(px(4.0))
        .overflow_hidden()
        .child(header)
}

/// Creates a compact OBS-style flat action button (e.g. `+`, `-`, `^`, `v`, toolbar pills).
pub(crate) fn action_button(
    id: impl Into<gpui::ElementId>,
    label: &str,
    bg_hex: u32,
    on_click: impl Fn(&mut StudioView, &mut Context<StudioView>) + 'static,
    cx: &mut Context<StudioView>,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(8.0))
        .py(px(4.0))
        .rounded(px(4.0))
        .bg(rgb(bg_hex))
        .text_size(px(11.0))
        .text_color(rgb(theme::TEXT_PRIMARY))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _event, _window, cx| {
            on_click(this, cx);
        }))
        .child(label.to_owned())
}

/// Creates a full-width OBS Controls dock button (`Start Streaming`, `Start Recording`, etc.).
pub(crate) fn control_button(
    id: impl Into<gpui::ElementId>,
    label: &str,
    active: bool,
    active_bg: u32,
    on_click: impl Fn(&mut StudioView, &mut Context<StudioView>) + 'static,
    cx: &mut Context<StudioView>,
) -> impl IntoElement {
    let bg = if active { active_bg } else { theme::BG_BUTTON };

    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w_full()
        .py(px(6.0))
        .px(px(10.0))
        .rounded(px(4.0))
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(if active {
            active_bg
        } else {
            theme::BORDER_SUBTLE
        }))
        .text_size(px(12.0))
        .text_color(rgb(theme::TEXT_PRIMARY))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _event, _window, cx| {
            on_click(this, cx);
        }))
        .child(label.to_owned())
}
