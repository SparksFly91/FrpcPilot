use super::*;
use preferences::LANGUAGES;

impl FrpcPilotWindow {
    pub(super) fn settings(&self, cx: &mut Context<Self>) -> Div {
        let general = self
            .panel(cx)
            .child(
                div()
                    .font_semibold()
                    .child(self.t("settings.general.title")),
            )
            .child(self.t("settings.general.language"))
            .child(self.options(LANGUAGE, LANGUAGES, cx))
            .child(self.t("settings.general.closeBehavior"))
            .child(self.options(
                CLOSE_BEHAVIOR,
                [
                    ("ask", self.t("closeDialog.ask")),
                    ("remember", self.t("closeDialog.remember")),
                ],
                cx,
            ))
            .child(self.t("settings.general.closeAction"))
            .child(self.options(
                CLOSE_CHOICE,
                [
                    ("tray", self.t("closeDialog.tray")),
                    ("exit", self.t("closeDialog.exit")),
                ],
                cx,
            ))
            .child(
                Button::new("show-guide")
                    .label(self.t("onboarding.replay"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.guide_step = Some(0);
                        cx.notify();
                    })),
            )
            .child(self.t("settings.general.autostart"))
            .child(match self.snapshot.autostart {
                Some(enabled) => div().child(
                    Button::new("autostart")
                        .label(self.t(if enabled {
                            "settings.general.autostartEnabled"
                        } else {
                            "settings.general.autostartDisabled"
                        }))
                        .disabled(self.pending)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.send(Command::SetAutostart(!enabled), cx)
                        })),
                ),
                None => div().text_sm().child(self.t(if cfg!(debug_assertions) {
                    "settings.general.autostartRequiresRelease"
                } else {
                    "settings.general.autostartUnsupported"
                })),
            });
        let backgrounds = std::iter::once(("none", self.t("settings.appearance.none"))).chain(
            preferences::BACKGROUNDS
                .iter()
                .map(|(key, label, _)| (*key, self.t(label))),
        );
        let appearance = self
            .panel(cx)
            .child(
                div()
                    .font_semibold()
                    .child(self.t("settings.appearance.title")),
            )
            .child(self.t("settings.appearance.themeMode"))
            .child(self.options(
                THEME,
                [
                    ("system", self.t("settings.appearance.system")),
                    ("light", self.t("settings.appearance.light")),
                    ("dark", self.t("settings.appearance.dark")),
                ],
                cx,
            ))
            .child(self.t("settings.appearance.background"))
            .child(self.options(BACKGROUND, backgrounds, cx))
            .child(
                Button::new("custom-background")
                    .label(self.t("settings.appearance.chooseCustomBackground"))
                    .disabled(self.pending)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_background(cx))),
            )
            .child(self.transparency(CARD, "settings.appearance.cardTransparency", cx))
            .child(self.transparency(MODAL, "settings.appearance.modalTransparency", cx))
            .child(self.transparency(OVERLAY, "settings.appearance.overlayTransparency", cx));
        let about = self
            .panel(cx)
            .child(div().font_semibold().child(self.t("about.title")))
            .child(format!(
                "{} {}",
                desktop::APP_NAME,
                env!("CARGO_PKG_VERSION")
            ))
            .child(self.snapshot.data_path.clone())
            .child(
                Button::new("quit-preview")
                    .label(self.t("tray.quit"))
                    .on_click(|_, _, cx| cx.quit()),
            )
            .child(
                Button::new("check-preview")
                    .label(self.t("about.checkUpdate"))
                    .disabled(self.pending)
                    .on_click(cx.listener(|this, _, _, cx| this.send(Command::CheckUpdate, cx))),
            )
            .when_some(self.snapshot.update_url.clone(), |panel, url| {
                panel.child(
                    Button::new("open-preview")
                        .label(self.t("preview.openRelease"))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(general)
            .child(appearance)
            .child(about)
    }

    pub(super) fn guide(&self, step: usize, cx: &mut Context<Self>) -> Div {
        let (title, detail) = [
            ("onboarding.serversTitle", "onboarding.serversDescription"),
            ("onboarding.tunnelsTitle", "onboarding.tunnelsDescription"),
            ("onboarding.downloadTitle", "onboarding.downloadDescription"),
            (
                "onboarding.dashboardTitle",
                "onboarding.dashboardDescription",
            ),
        ][step];
        self.panel(cx)
            .bg(self.panel_color(MODAL, cx))
            .child(div().font_semibold().child(self.t("onboarding.title")))
            .child(self.t(title))
            .child(self.t(detail))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .when(step > 0, |row| {
                        row.child(
                            Button::new("guide-back")
                                .label(self.t("preview.previous"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.guide_step = Some(step - 1);
                                    cx.notify();
                                })),
                        )
                    })
                    .when(step < 3, |row| {
                        row.child(
                            Button::new("guide-next")
                                .label(self.t("preview.next"))
                                .primary()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.guide_step = Some(step + 1);
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("guide-close")
                            .label(self.t(if step == 3 {
                                "common.confirm"
                            } else {
                                "common.cancel"
                            }))
                            .disabled(self.pending)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.guide_step = None;
                                this.send(Command::SetPreference(ONBOARDING, "true".into()), cx);
                            })),
                    ),
            )
    }

    fn options(
        &self,
        preference: &'static str,
        values: impl IntoIterator<Item = (&'static str, &'static str)>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut row = div().flex().flex_wrap().gap_2();
        for (key, label) in values {
            let button = Button::new(format!("{preference}-{key}"))
                .label(label.to_owned())
                .disabled(
                    self.pending
                        || (preference == CLOSE_CHOICE && key == "tray" && self.tray.is_none()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.send(Command::SetPreference(preference, key.into()), cx);
                }));
            row = row.child(if self.snapshot.preferences.get(preference) == key {
                button.primary()
            } else {
                button
            });
        }
        row
    }

    fn transparency(&self, key: &'static str, label: &'static str, cx: &mut Context<Self>) -> Div {
        let value = self.snapshot.preferences.percent(key);
        let mut row =
            div()
                .flex()
                .gap_2()
                .items_center()
                .child(format!("{} {}%", self.t(label), value));
        for (index, next, text) in [
            (0usize, value.saturating_sub(5), "−"),
            (1, value.saturating_add(5).min(100), "+"),
        ] {
            row = row.child(
                Button::new((key, index))
                    .label(text)
                    .disabled(self.pending || value == next)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.send(Command::SetPreference(key, next.to_string()), cx);
                    })),
            );
        }
        row
    }

    fn choose_background(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                self.t("settings.appearance.chooseCustomBackground")
                    .to_owned()
                    .into(),
            ),
        });
        self.pending = true;
        cx.notify();
        cx.spawn(async move |entity, cx| {
            let result = chosen.await;
            let _ = entity.update(cx, |this, cx| {
                this.pending = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.importing_background = true;
                            this.send(Command::SetBackground(path), cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => this.error = Some(error.to_string()),
                    Err(error) => this.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
