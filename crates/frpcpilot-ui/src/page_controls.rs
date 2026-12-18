use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::SelectState;
use gpui_kit::component::{ActiveTheme as _, IndexPath, StyledExt as _, WindowExt as _, h_flex};
use gpui_kit::*;
use rust_i18n::t;

use crate::theme;

#[derive(Clone)]
pub(crate) struct Choice(pub &'static str, pub String);

impl SearchableListItem for Choice {
    type Value = &'static str;

    fn title(&self) -> SharedString {
        self.1.clone().into()
    }

    fn value(&self) -> &Self::Value {
        &self.0
    }
}

pub(crate) type ChoiceState = SelectState<SearchableVec<Choice>>;

pub(crate) fn choices(
    items: Vec<Choice>,
    value: &str,
    window: &mut Window,
    cx: &mut Context<ChoiceState>,
) -> ChoiceState {
    let row = items.iter().position(|item| item.0 == value).unwrap_or(0);
    SelectState::new(
        SearchableVec::new(items),
        Some(IndexPath::default().row(row)),
        window,
        cx,
    )
}

pub(crate) fn panel(cx: &App) -> Div {
    let tokens = theme::tokens(cx);
    div()
        .rounded(px(tokens.radius))
        .bg(tokens.card_fill(false))
        .border_1()
        .border_color(cx.theme().border.opacity(0.6))
}

pub(crate) fn page_header(title: String, actions: impl IntoElement, cx: &App) -> Div {
    panel(cx)
        .flex()
        .items_center()
        .justify_between()
        .flex_shrink_0()
        .gap_3()
        .px_5()
        .py_3()
        .child(div().text_lg().font_semibold().child(title))
        .child(actions)
}

pub(crate) fn grid_columns(window: &Window) -> u16 {
    // The sidebar, shell spacing, and scroll panel occupy about 280 px.
    (((window.viewport_size().width.as_f32() - 280. + 16.) / 346.) as u16).clamp(1, 3)
}

pub(crate) fn notice(
    window: AnyWindowHandle,
    cx: &mut App,
    message: String,
    kind: NotificationType,
) {
    let _ = window.update(cx, |_, window, cx| {
        notify(window, cx, message, kind);
    });
}

pub(crate) fn notify(window: &mut Window, cx: &mut App, message: String, kind: NotificationType) {
    window.push_notification(Notification::new().message(message).with_type(kind), cx);
}

pub(crate) fn confirm_delete(
    title: String,
    message: String,
    window: &mut Window,
    cx: &mut App,
    on_confirm: impl Fn(&mut App) + Clone + 'static,
) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let confirm = on_confirm.clone();
        dialog
            .title(title.clone())
            .w(px(420.))
            .bg(theme::dialog_fill(cx))
            .child(div().text_sm().child(message.clone()))
            .footer(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-delete")
                            .label(t!("common.cancel").to_string())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("confirm-delete")
                            .danger()
                            .label(t!("common.confirm").to_string())
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                confirm(cx);
                            }),
                    ),
            )
    });
}
