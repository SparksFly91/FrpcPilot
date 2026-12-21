mod import;

use std::collections::{HashMap, HashSet};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::progress::Progress as ProgressBar;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent};
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;
use tokio::sync::watch;

use frpcpilot_core::frp_release::{self, PLATFORMS, Progress, ReleaseAsset};
use frpcpilot_core::models::FrpDownload;
use frpcpilot_core::repo::current_platform;

use self::import::ImportForm;
use crate::page_controls::{
    Choice, ChoiceState, choices, confirm_delete, grid_columns, notice, notify, page_header, panel,
};
use crate::services::Services;

pub(crate) struct DownloadsView {
    catalog: Vec<ReleaseAsset>,
    installed: Vec<FrpDownload>,
    filter: Entity<ChoiceState>,
    _selection: Subscription,
    loading_catalog: bool,
    loading_installed: bool,
    catalog_error: Option<String>,
    installed_error: Option<String>,
    writing: bool,
    picking: bool,
    active_download: Option<(String, Progress)>,
    window: AnyWindowHandle,
}

impl DownloadsView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (os, arch) = current_platform();
        let current = format!("{os}_{arch}");
        let filter = cx.new(|cx| choices(platform_choices(), &current, window, cx));
        let selection = cx.subscribe(&filter, |_, _, _: &SelectEvent<_>, cx| cx.notify());
        let mut page = Self {
            catalog: Vec::new(),
            installed: Vec::new(),
            filter,
            _selection: selection,
            loading_catalog: false,
            loading_installed: false,
            catalog_error: None,
            installed_error: None,
            writing: false,
            picking: false,
            active_download: None,
            window: window.window_handle(),
        };
        page.refresh(cx);
        page
    }

    pub(crate) fn language_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter.update(cx, |state, cx| {
            let selected = state.selected_value().copied().unwrap_or("");
            state.set_items(SearchableVec::new(platform_choices()), window, cx);
            state.set_selected_value(&selected, window, cx);
        });
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading_catalog || self.loading_installed || self.writing {
            return;
        }
        self.loading_catalog = true;
        self.loading_installed = true;
        self.catalog_error = None;
        self.installed_error = None;
        cx.notify();
        let services = cx.global::<Services>();
        let runtime = services.runtime.handle();
        let pool = services.initialized.pool.clone();
        let http = services.http.clone();
        let paths = services.initialized.paths.clone();
        let local = runtime.spawn(async move { frp_release::installed(&pool, &paths).await });
        let remote = runtime.spawn(async move { frp_release::fetch(&http).await });
        cx.spawn(async move |this, cx| {
            let result = local
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |page, cx| {
                page.loading_installed = false;
                match result {
                    Ok(items) => page.installed = items,
                    Err(message) => page.installed_error = Some(message),
                }
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = remote
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |page, cx| {
                page.loading_catalog = false;
                match result {
                    Ok(items) => page.catalog = items,
                    Err(message) => page.catalog_error = Some(message),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn storage_busy(&self) -> bool {
        self.writing || self.picking || self.loading_installed || self.installed_error.is_some()
    }

    fn start_download(&mut self, asset: ReleaseAsset, cx: &mut Context<Self>) {
        if self.storage_busy() {
            return;
        }
        let info = asset.info();
        let key = card_key(&info.version, &info.platform);
        let initial = Progress::Downloading {
            downloaded: 0,
            total: u64::try_from(info.size).unwrap_or(0),
        };
        self.active_download = Some((key, initial));
        self.writing = true;
        cx.notify();
        let (sender, mut progress) = watch::channel(initial);
        let services = cx.global::<Services>();
        let runtime = services.runtime.handle();
        let pool = services.initialized.pool.clone();
        let paths = services.initialized.paths.clone();
        let http = services.http.clone();
        let mut task = runtime.spawn(async move {
            frp_release::download(&pool, &paths, &http, asset, |progress| {
                sender.send_replace(progress);
            })
            .await
        });
        cx.spawn(async move |this, cx| {
            let mut receiving = true;
            let result = loop {
                tokio::select! {
                    result = &mut task => break result,
                    update = progress.changed(), if receiving => {
                        if update.is_err() {
                            receiving = false;
                        } else {
                            let progress = *progress.borrow_and_update();
                            let _ = this.update(cx, |page, cx| {
                                if let Some((_, current)) = page.active_download.as_mut() { *current = progress; }
                                cx.notify();
                            });
                        }
                    }
                }
            }.map_err(|e| e.to_string()).and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |page, cx| {
                page.writing = false;
                page.active_download = None;
                match result {
                    Ok(item) => {
                        page.add_installed(item, cx);
                        notice(page.window, cx, t!("frp.downloadSuccess").to_string(), NotificationType::Success);
                    }
                    Err(message) => notice(page.window, cx, message, NotificationType::Error),
                }
                cx.notify();
            });
        }).detach();
    }

    fn add_installed(&mut self, item: FrpDownload, cx: &mut Context<Self>) {
        self.installed.insert(0, item);
        cx.notify();
    }

    fn delete(&mut self, id: i64, cx: &mut Context<Self>) {
        if self.storage_busy() {
            return;
        }
        if cx.global::<Services>().runner.uses_download(id) {
            let window = self.window;
            cx.defer(move |cx| {
                notice(
                    window,
                    cx,
                    t!("frp.versionInUse").to_string(),
                    NotificationType::Warning,
                );
            });
            return;
        }
        self.writing = true;
        cx.notify();
        let services = cx.global::<Services>();
        let runtime = services.runtime.handle();
        let pool = services.initialized.pool.clone();
        let paths = services.initialized.paths.clone();
        cx.spawn(async move |this, cx| {
            let result = runtime
                .spawn(async move { frp_release::delete(&pool, &paths, id).await })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = this.update(cx, |page, cx| {
                page.writing = false;
                match result {
                    Ok(()) => {
                        page.installed.retain(|item| item.id != id);
                        notice(
                            page.window,
                            cx,
                            t!("frp.deleteSuccess").to_string(),
                            NotificationType::Success,
                        );
                    }
                    Err(message) => notice(page.window, cx, message, NotificationType::Error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.storage_busy() {
            return;
        }
        self.picking = true;
        cx.notify();
        let pick =
            cx.background_spawn(async { frpcpilot_platform::dialogs::pick_frpc_executable() });
        cx.spawn_in(window, async move |this, cx| {
            let file = pick.await;
            let _ = cx.update(|window, cx| {
                let _ = this.update(cx, |page, cx| {
                    page.picking = false;
                    cx.notify();
                    let Some(file) = file else {
                        return;
                    };
                    let owner = cx.entity().downgrade();
                    let form = cx.new(|cx| ImportForm::new(owner, file, window, cx));
                    let content = form.clone();
                    let dialog_id = window.open_dialog(cx, move |dialog, _, cx| {
                        let form = content.clone();
                        dialog
                            .title(t!("frp.import").to_string())
                            .w(px(480.))
                            .bg(crate::theme::dialog_fill(cx))
                            .overlay_closable(false)
                            .on_cancel(move |_, _, cx| form.read(cx).can_cancel())
                            .child(content.clone())
                    });
                    form.update(cx, |form, _| form.attach(dialog_id));
                });
            });
        })
        .detach();
    }

    fn card(
        &self,
        asset: Option<&ReleaseAsset>,
        local: Option<&FrpDownload>,
        cx: &mut Context<Self>,
    ) -> Div {
        let info = asset.map(ReleaseAsset::info);
        let version = info
            .map(|r| r.version.as_str())
            .or_else(|| local.map(|r| r.version.as_str()));
        let Some(version) = version else {
            return div();
        };
        let platform = info
            .map(|r| r.platform.as_str())
            .or_else(|| local.map(|r| r.platform.as_str()))
            .unwrap_or("");
        let key = local.map_or_else(
            || card_key(version, platform),
            |item| format!("local-{}", item.id),
        );
        let muted = cx.theme().muted_foreground;
        let size = local
            .map(|r| r.file_size)
            .or_else(|| info.map(|r| r.size))
            .unwrap_or(0);
        let progress = self
            .active_download
            .as_ref()
            .filter(|(id, _)| id == &key)
            .map(|(_, progress)| *progress);
        let busy = self.storage_busy();
        let mut actions = h_flex().flex_wrap().gap_2();
        if let Some(item) = local {
            if let Some(path) = &item.frpc_path {
                let path = path.clone();
                actions = actions.child(
                    Button::new(button_id(&key, "copy-path"))
                        .small()
                        .label(t!("frp.copyPath").to_string())
                        .on_click(move |_, window, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                            notify(
                                window,
                                cx,
                                t!("common.copySuccess").to_string(),
                                NotificationType::Success,
                            );
                        }),
                );
            }
            let id = item.id;
            let delete_prompt =
                t!("frp.deleteConfirm", version = version, platform = platform).to_string();
            actions = actions.child(
                Button::new(button_id(&key, "delete"))
                    .small()
                    .ghost()
                    .icon(IconName::Trash)
                    .label(t!("frp.delete").to_string())
                    .disabled(busy)
                    .on_click(cx.listener(move |_, _: &ClickEvent, window, cx| {
                        let owner = cx.entity().downgrade();
                        confirm_delete(
                            t!("frp.delete").to_string(),
                            delete_prompt.clone(),
                            window,
                            cx,
                            move |cx| {
                                let _ = owner.update(cx, |page, cx| page.delete(id, cx));
                            },
                        );
                    })),
            );
        } else if let Some(asset) = asset {
            let candidate = asset.clone();
            actions = actions.child(
                Button::new(button_id(&key, "download"))
                    .small()
                    .primary()
                    .icon(IconName::Download)
                    .label(t!("frp.download").to_string())
                    .loading(progress.is_some())
                    .disabled(busy)
                    .on_click(cx.listener(move |page, _: &ClickEvent, _, cx| {
                        page.start_download(candidate.clone(), cx)
                    })),
            );
        }
        if let Some(info) = info {
            let url = info.download_url.clone();
            actions = actions.child(
                Button::new(button_id(&key, "copy-url"))
                    .small()
                    .ghost()
                    .label(t!("frp.copyLink").to_string())
                    .on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(url.clone()));
                        notify(
                            window,
                            cx,
                            t!("frp.copySuccess").to_string(),
                            NotificationType::Success,
                        );
                    }),
            );
        }
        panel(cx)
            .flex()
            .flex_col()
            .min_w_0()
            .gap_3()
            .p_4()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .items_center()
                    .child(div().font_semibold().child(version.to_owned()))
                    .child(Tag::info().child(platform.to_owned()))
                    .when_some(local, |row, record| {
                        row.child(Tag::success().child(if record.source == "import" {
                            t!("frp.local").to_string()
                        } else {
                            t!("frp.downloaded").to_string()
                        }))
                    }),
            )
            .child(
                div().text_sm().truncate().text_color(muted).child(
                    info.map(|r| r.file_name.clone())
                        .or_else(|| local.map(|r| r.file_name.clone()))
                        .unwrap_or_default(),
                ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .text_xs()
                    .text_color(muted)
                    .child(format!("{:.1} MiB", size.max(0) as f64 / 1048576.))
                    .when_some(info.and_then(|r| r.published_at.get(..10)), |row, date| {
                        row.child(date.to_owned())
                    }),
            )
            .when_some(progress, |card, progress| {
                let (label, value) = match progress {
                    Progress::Downloading { downloaded, total } if total > 0 => {
                        let value = (downloaded as f32 / total as f32 * 100.).min(100.);
                        (
                            format!("{} {:.0}%", t!("frp.status.downloading"), value),
                            Some(value),
                        )
                    }
                    Progress::Downloading { .. } => {
                        (t!("frp.status.downloading").to_string(), None)
                    }
                    Progress::Extracting => (t!("frp.status.extracting").to_string(), None),
                };
                card.child(
                    v_flex().gap_1().text_xs().child(label.clone()).child(
                        ProgressBar::new(button_id(&key, "progress"))
                            .w_full()
                            .value(value.unwrap_or(0.))
                            .loading(value.is_none())
                            .accessibility_label(label),
                    ),
                )
            })
            .child(actions)
    }
}

fn card_key(version: &str, platform: &str) -> String {
    format!(
        "{}-{platform}",
        frp_release::normalize_version(version)
            .as_deref()
            .unwrap_or(version)
    )
}

fn button_id(key: &str, purpose: &str) -> SharedString {
    SharedString::from(format!("frp-{purpose}-{key}"))
}

fn platform_choices() -> Vec<Choice> {
    std::iter::once(Choice("", t!("frp.allPlatforms").to_string()))
        .chain(
            PLATFORMS
                .into_iter()
                .map(|platform| Choice(platform, platform.to_owned())),
        )
        .collect()
}

impl Render for DownloadsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let platform = self.filter.read(cx).selected_value().copied().unwrap_or("");
        let header = page_header(
            t!("menu.download").to_string(),
            h_flex()
                .flex_shrink_0()
                .gap_2()
                .child(
                    Select::new(&self.filter)
                        .w(px(154.))
                        .accessibility_label(t!("frp.platformFilter").to_string()),
                )
                .child(
                    Button::new("frp-refresh")
                        .icon(IconName::RefreshCw)
                        .label(t!("frp.refresh").to_string())
                        .loading(self.loading_catalog)
                        .disabled(self.loading_catalog || self.loading_installed || self.writing)
                        .on_click(cx.listener(|page, _: &ClickEvent, _, cx| page.refresh(cx))),
                )
                .child(
                    Button::new("frp-import")
                        .primary()
                        .icon(IconName::Plus)
                        .label(t!("frp.import").to_string())
                        .loading(self.picking)
                        .disabled(self.storage_busy())
                        .on_click(cx.listener(|page, _: &ClickEvent, window, cx| {
                            page.choose_import(window, cx)
                        })),
                ),
            cx,
        );
        let filtered = |value: &str| platform.is_empty() || value == platform;
        let mut matched: HashMap<_, _> = self
            .installed
            .iter()
            .filter(|item| filtered(&item.platform))
            .map(|item| (card_key(&item.version, &item.platform), item))
            .collect();
        let columns = grid_columns(window);
        let mut grid = div().grid().grid_cols(columns).gap_4().w_full();
        let mut count = 0;
        let mut shown = HashSet::new();
        for asset in self
            .catalog
            .iter()
            .filter(|asset| filtered(&asset.info().platform))
        {
            let info = asset.info();
            let local = matched.remove(&card_key(&info.version, &info.platform));
            if let Some(local) = local {
                shown.insert(local.id);
            }
            grid = grid.child(self.card(Some(asset), local, cx));
            count += 1;
        }
        for item in &self.installed {
            if filtered(&item.platform) && !shown.contains(&item.id) {
                grid = grid.child(self.card(None, Some(item), cx));
                count += 1;
            }
        }
        let loading = self.loading_catalog || self.loading_installed;
        let muted = cx.theme().muted_foreground;
        let mut body = v_flex().gap_3().p_5();
        for message in [&self.catalog_error, &self.installed_error]
            .into_iter()
            .flatten()
        {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(message.clone()),
            );
        }
        if count == 0 && loading {
            grid = grid.children(
                (0..columns).map(|_| panel(cx).p_4().child(Skeleton::new().w_full().h(px(96.)))),
            );
        } else if count == 0 {
            body = body.child(
                div()
                    .py_16()
                    .text_center()
                    .text_color(muted)
                    .child(t!("frp.empty").to_string()),
            );
        }
        v_flex().size_full().gap_3().child(header).child(
            panel(cx)
                .id("frp-download-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(body.child(grid)),
        )
    }
}
