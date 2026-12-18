use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogFooter, DialogId};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, StyledExt as _, WindowExt as _, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use frpcpilot_core::frp_release;

use super::DownloadsView;
use crate::page_controls::notify;
use crate::services::Services;

pub(super) struct ImportForm {
    owner: WeakEntity<DownloadsView>,
    file: PathBuf,
    version: Entity<InputState>,
    dialog: Option<DialogId>,
    saving: bool,
    error: Option<String>,
}

impl ImportForm {
    pub(super) fn new(
        owner: WeakEntity<DownloadsView>,
        file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let version = cx.new(|cx| InputState::new(window, cx).placeholder("v0.71.0"));
        Self {
            owner,
            file,
            version,
            dialog: None,
            saving: false,
            error: None,
        }
    }

    pub(super) fn attach(&mut self, dialog: DialogId) {
        self.dialog = Some(dialog);
    }

    pub(super) fn can_cancel(&self) -> bool {
        !self.saving
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(version) = frp_release::normalize_version(&self.version.read(cx).value()) else {
            self.error = Some(t!("frp.importVersionInvalid").to_string());
            cx.notify();
            return;
        };
        self.saving = true;
        self.error = None;
        cx.notify();
        let services = cx.global::<Services>();
        let runtime = services.runtime.handle();
        let pool = services.initialized.pool.clone();
        let paths = services.initialized.paths.clone();
        let file = self.file.clone();
        let owner = self.owner.clone();
        let id = self.dialog;
        cx.spawn_in(window, async move |this, cx| {
            let result = runtime
                .spawn(async move { frp_release::import(&pool, &paths, file, &version).await })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = cx.update(|window, cx| match result {
                Ok(record) => {
                    let _ = owner.update(cx, |view, cx| view.add_installed(record, cx));
                    if let Some(id) = id {
                        window.close_dialog_by_id(id, cx);
                    }
                    notify(
                        window,
                        cx,
                        t!("frp.importSuccess", count = 1).to_string(),
                        NotificationType::Success,
                    );
                }
                Err(message) => {
                    let _ = this.update(cx, |form, cx| {
                        form.error = Some(message);
                        form.saving = false;
                        cx.notify();
                    });
                }
            });
        })
        .detach();
    }
}

impl Render for ImportForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_3()
            .child(
                div()
                    .truncate()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.file.display().to_string()),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .child(t!("frp.importVersion").to_string()),
                    )
                    .child(Input::new(&self.version).disabled(self.saving)),
            )
            .when_some(self.error.clone(), |form, error| {
                form.child(div().text_sm().text_color(cx.theme().danger).child(error))
            })
            .child(
                DialogFooter::new()
                    .child(
                        Button::new("frp-import-cancel")
                            .label(t!("common.cancel").to_string())
                            .disabled(self.saving)
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("frp-import-confirm")
                            .primary()
                            .label(t!("frp.import").to_string())
                            .loading(self.saving)
                            .disabled(self.saving)
                            .on_click(cx.listener(|form, _: &ClickEvent, window, cx| {
                                form.submit(window, cx)
                            })),
                    ),
            )
    }
}
