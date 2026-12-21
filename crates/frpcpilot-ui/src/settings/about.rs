use std::sync::Arc;

use frpcpilot_core::prefs::keys;
use frpcpilot_platform::{dialogs, updater};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use super::{SettingsView, description, persist, section};
use crate::assets::{APP_ICON, WECHAT_QR};
use crate::page_controls::notify;
use crate::services::Services;
use crate::theme;

const REPO: &str = "https://github.com/SparksFly91/FrpcPilot";
const EMAIL: &str = "wu434425608@163.com";

impl SettingsView {
    pub(super) fn about(&self, cx: &mut Context<Self>) -> Div {
        let current = cx.global::<Services>().version;
        let update = self.updates.read(cx);
        let available = update.has_update();
        let checking = update.checking;
        let mut flow = v_flex().gap_3();
        for step in 1..=4 {
            flow = flow.child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(
                        div()
                            .w(px(24.))
                            .h(px(24.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(cx.theme().list_active)
                            .text_color(cx.theme().primary)
                            .text_xs()
                            .child(step.to_string()),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .child(t!(format!("about.flow.step{step}Title")).to_string()),
                            )
                            .child(description(&format!("about.flow.step{step}Desc"), cx)),
                    ),
            );
        }
        v_flex()
            .gap_3()
            .w_full()
            .child(
                section("about.versionTitle", cx).child(
                    h_flex()
                        .flex_wrap()
                        .justify_between()
                        .gap_3()
                        .child(
                            h_flex()
                                .gap_3()
                                .child(img(APP_ICON).w(px(40.)).h(px(40.)).rounded_md())
                                .child(
                                    v_flex()
                                        .gap_1()
                                        .child(div().font_semibold().child("FrpcPilot"))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format!(
                                                    "{} v{current}",
                                                    t!("about.currentVersion")
                                                )),
                                        ),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .when(available, |row| {
                                    row.child(
                                        div()
                                            .w(px(7.))
                                            .h(px(7.))
                                            .rounded_full()
                                            .bg(cx.theme().danger),
                                    )
                                })
                                .child(
                                    Button::new("about-check-update")
                                        .primary()
                                        .label(t!("about.checkUpdate").to_string())
                                        .disabled(checking)
                                        .loading(checking)
                                        .on_click(cx.listener(
                                            |view, _: &ClickEvent, window, cx| {
                                                view.updates.update(cx, |update, cx| {
                                                    update.check(true, window, cx);
                                                });
                                            },
                                        )),
                                ),
                        ),
                ),
            )
            .child(
                section("about.introTitle", cx)
                    .child(description("about.intro", cx))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(Tag::info().child("Rust"))
                            .child(Tag::info().child("GPUI Kit"))
                            .child(Tag::secondary().child("SQLite"))
                            .child(Tag::secondary().child("Tokio")),
                    ),
            )
            .child(section("about.flowTitle", cx).child(flow))
            .child(
                section("about.repoTitle", cx)
                    .child(description("about.repoDesc", cx))
                    .child(
                        Button::new("about-repository")
                            .label(t!("about.openRepo").to_string())
                            .on_click(|_, window, cx| open_repository(window, cx)),
                    ),
            )
            .child(
                section("about.contactTitle", cx)
                    .child(description("about.contactDesc", cx))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                Button::new("about-email")
                                    .ghost()
                                    .label(EMAIL)
                                    .accessibility_label(t!("about.email").to_string())
                                    .on_click(|_, window, cx| {
                                        if dialogs::open_mailto(EMAIL).is_err() {
                                            copy_email(window, cx);
                                        }
                                    }),
                            )
                            .child(
                                Button::new("about-copy-email")
                                    .label(t!("common.copy").to_string())
                                    .on_click(|_, window, cx| copy_email(window, cx)),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .justify_between()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_semibold()
                                            .child(t!("about.wechat").to_string()),
                                    )
                                    .child(description("about.wechatTip", cx)),
                            )
                            .child(
                                Button::new("about-wechat")
                                    .ghost()
                                    .w(px(88.))
                                    .h(px(88.))
                                    .p_1()
                                    .accessibility_label(t!("about.wechat").to_string())
                                    .child(
                                        img(WECHAT_QR).size_full().object_fit(ObjectFit::Contain),
                                    )
                                    .on_click(|_, window, cx| {
                                        window.open_dialog(cx, |dialog, _, cx| {
                                            dialog
                                                .title(t!("about.wechat").to_string())
                                                .w(px(344.))
                                                .bg(theme::dialog_fill(cx))
                                                .child(
                                                    img(WECHAT_QR)
                                                        .w_full()
                                                        .h(px(280.))
                                                        .object_fit(ObjectFit::Contain),
                                                )
                                        });
                                    }),
                            ),
                    ),
            )
    }
}

#[derive(Default)]
pub(crate) struct UpdateCheck {
    pub(crate) checking: bool,
    checked_silently: bool,
    available: Option<updater::LatestRelease>,
    prepared: Option<Arc<updater::StagedUpdate>>,
    applying: bool,
}

impl UpdateCheck {
    pub(crate) fn has_update(&self) -> bool {
        self.available.is_some()
    }

    pub(crate) fn check_once(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.checked_silently {
            self.check(false, window, cx);
        }
    }

    pub(crate) fn check(&mut self, manual: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.checking || self.applying {
            return;
        }
        if manual && self.prepared.is_some() {
            self.show_update(window, cx);
            return;
        }
        self.checking = true;
        self.checked_silently = true;
        cx.notify();
        let services = cx.global::<Services>();
        let http = services.http.clone();
        let current = services.version;
        let paths = services.initialized.paths.clone();
        let ignored = services
            .preferences
            .get(keys::IGNORED_UPDATE)
            .unwrap_or_default();
        let task = services.runtime.spawn(async move {
            let release = updater::check(&http, current)
                .await?
                .filter(|release| manual || !updater::same_version(&ignored, &release.version));
            let prepared = match &release {
                Some(release) => release.download(&http, &paths).await,
                None => Ok(None),
            };
            Ok::<_, String>((release, prepared))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await.unwrap_or_else(|error| Err(error.to_string()));
            let _ = cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.checking = false;
                    match result {
                        Ok((Some(release), prepared)) => {
                            view.available = Some(release);
                            view.prepared = None;
                            match prepared {
                                Ok(prepared) => view.prepared = prepared.map(Arc::new),
                                Err(error) if manual => {
                                    notify(window, cx, error, NotificationType::Error)
                                }
                                Err(error) => tracing::warn!("Update download failed: {error}"),
                            }
                            if manual || (view.prepared.is_some() && !window.has_active_dialog(cx))
                            {
                                view.show_update(window, cx);
                            }
                        }
                        Ok((None, _)) => {
                            view.available = None;
                            view.prepared = None;
                            if manual {
                                notify(
                                    window,
                                    cx,
                                    t!("update.upToDate").to_string(),
                                    NotificationType::Success,
                                );
                            }
                        }
                        Err(message) if manual => notify(
                            window,
                            cx,
                            t!("update.checkFailed", message = message).to_string(),
                            NotificationType::Error,
                        ),
                        _ => {}
                    }
                    cx.notify();
                })
            });
        })
        .detach();
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.applying {
            return;
        }
        let Some(prepared) = self.prepared.clone() else {
            return;
        };
        if let Err(error) = cx.global::<Services>().preferences.flush() {
            notify(window, cx, error.to_string(), NotificationType::Error);
            return;
        }
        self.applying = true;
        crate::window_close::set_installing_update(cx, true);
        cx.notify();
        let install = cx.background_spawn(async move { prepared.install() });
        cx.spawn_in(window, async move |view, cx| {
            let result = install.await;
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.applying = false;
                    crate::window_close::set_installing_update(cx, false);
                    match result {
                        Ok(executable) => {
                            cx.set_restart_path(executable);
                            window.defer(cx, |_, cx| cx.restart());
                        }
                        Err(error) => {
                            notify(window, cx, error.to_string(), NotificationType::Error)
                        }
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    fn show_update(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(update) = self.available.clone() else {
            return;
        };
        let view = cx.entity().downgrade();
        let current = cx.global::<Services>().version;
        window.open_dialog(cx, move |dialog, _, cx| {
            let latest = update.version.clone();
            let release_url = update.url.clone();
            let owner = view.clone();
            let apply = view.clone();
            let (ready, applying) = view.upgrade().map_or((false, false), |view| {
                let state = view.read(cx);
                (state.prepared.is_some(), state.applying)
            });
            let mut body = v_flex()
                .gap_3()
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Tag::secondary()
                                .child(format!("{} v{current}", t!("about.currentVersion"))),
                        )
                        .child(
                            Tag::success().child(
                                t!("about.newVersion", version = latest.trim_start_matches('v'))
                                    .to_string(),
                            ),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(t!("update.log").to_string()),
                );
            if update.notes.trim().is_empty() {
                body = body.child(description("update.emptyLog", cx));
            } else {
                body = body.child(TextView::markdown(
                    "settings-update-notes",
                    update.notes.clone(),
                ));
            }
            dialog
                .title(t!("update.title", version = latest.trim_start_matches('v')).to_string())
                .w(px(560.))
                .bg(theme::dialog_fill(cx))
                .child(body)
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("settings-ignore-update")
                                .label(t!("update.ignore").to_string())
                                .disabled(applying)
                                .on_click(move |_, window, cx| {
                                    if persist(window, cx, keys::IGNORED_UPDATE, latest.clone()) {
                                        let _ = owner.update(cx, |view, cx| {
                                            view.available = None;
                                            view.prepared = None;
                                            cx.notify();
                                        });
                                        window.close_dialog(cx);
                                        notify(
                                            window,
                                            cx,
                                            t!("update.ignoreSuccess").to_string(),
                                            NotificationType::Success,
                                        );
                                    }
                                }),
                        )
                        .child(
                            Button::new("settings-open-release")
                                .when(!ready, |button| button.primary())
                                .label(t!("settings.about.openReleases").to_string())
                                .on_click(move |_, window, cx| open_link(&release_url, window, cx)),
                        )
                        .when(ready, |footer| {
                            footer.child(
                                Button::new("settings-apply-update")
                                    .primary()
                                    .label(t!("update.restartToInstall").to_string())
                                    .disabled(applying)
                                    .loading(applying)
                                    .on_click(move |_, window, cx| {
                                        let _ = apply.update(cx, |view, cx| view.apply(window, cx));
                                    }),
                            )
                        }),
                )
        });
    }
}

fn copy_email(window: &mut Window, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(EMAIL.into()));
    notify(
        window,
        cx,
        t!("common.copySuccess").to_string(),
        NotificationType::Success,
    );
}

fn open_link(url: &str, window: &mut Window, cx: &mut App) {
    if let Err(error) = dialogs::open_url(url) {
        notify(window, cx, error, NotificationType::Error);
    }
}

pub(crate) fn open_repository(window: &mut Window, cx: &mut App) {
    open_link(REPO, window, cx);
}
