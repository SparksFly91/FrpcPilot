mod form;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use frpcpilot_core::models::Tunnel;
use frpcpilot_core::repo::tunnel;

use self::form::TunnelForm;
use crate::page_controls::{confirm_delete, grid_columns, notice, page_header, panel};
use crate::services::Services;

#[derive(Clone, Copy)]
enum Change {
    Delete,
    Pin(bool),
    Enable(bool),
}

pub(crate) struct TunnelsView {
    items: Vec<Tunnel>,
    loading: bool,
    writing: bool,
    refresh_pending: bool,
    error: Option<String>,
    window: AnyWindowHandle,
}

impl TunnelsView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            items: Vec::new(),
            loading: false,
            writing: false,
            refresh_pending: false,
            error: None,
            window: window.window_handle(),
        };
        view.refresh(cx);
        view
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.writing {
            self.refresh_pending = true;
            return;
        }
        self.refresh_pending = false;
        self.loading = true;
        self.error = None;
        cx.notify();
        let services = cx.global::<Services>();
        let pool = services.initialized.pool.clone();
        let runtime = services.runtime.handle();
        cx.spawn(async move |this, cx| {
            let result = runtime
                .spawn(async move { tunnel::list(&pool).await.map_err(|error| error.to_string()) })
                .await
                .unwrap_or_else(|error| Err(error.to_string()));
            let _ = this.update(cx, |view, cx| {
                view.loading = false;
                match result {
                    Ok(items) => view.items = items,
                    Err(message) => view.error = Some(message),
                }
                cx.notify();
                if view.refresh_pending {
                    view.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn open_form(&self, item: Option<&Tunnel>, window: &mut Window, cx: &mut Context<Self>) {
        let title = if item.is_some() {
            t!("tunnel.form.editTitle")
        } else {
            t!("tunnel.form.addTitle")
        }
        .to_string();
        let owner = cx.entity().downgrade();
        let form = cx.new(|cx| TunnelForm::new(owner, item, window, cx));
        let dialog_form = form.clone();
        let id = window.open_dialog(cx, move |dialog, _, cx| {
            let form = dialog_form.clone();
            dialog
                .title(title.clone())
                .w(px(660.))
                .bg(crate::theme::dialog_fill(cx))
                .overlay_closable(false)
                .on_cancel(move |_, _, cx| form.read(cx).can_cancel())
                .child(dialog_form.clone())
        });
        form.update(cx, |form, _| form.attach(id));
    }

    fn saved(&mut self, tunnel: Tunnel, cx: &mut Context<Self>) {
        self.items.retain(|item| item.id != tunnel.id);
        self.items.push(tunnel);
        self.items
            .sort_by_key(|item| (!item.pinned, item.sort, item.id));
        cx.notify();
    }

    fn change(&mut self, id: i64, change: Change, cx: &mut Context<Self>) {
        if self.loading || self.writing {
            return;
        }
        self.writing = true;
        cx.notify();
        let services = cx.global::<Services>();
        let pool = services.initialized.pool.clone();
        let runtime = services.runtime.handle();
        cx.spawn(async move |this, cx| {
            let result = runtime
                .spawn(async move {
                    match change {
                        Change::Delete => tunnel::delete(&pool, id).await.map(|()| None),
                        Change::Pin(value) => tunnel::set_pinned(&pool, id, value).await.map(Some),
                        Change::Enable(value) => {
                            tunnel::set_enabled(&pool, id, value).await.map(Some)
                        }
                    }
                    .map_err(|error| error.to_string())
                })
                .await
                .unwrap_or_else(|error| Err(error.to_string()));
            let _ = this.update(cx, |view, cx| {
                view.writing = false;
                match result {
                    Ok(Some(item)) => view.saved(item, cx),
                    Ok(None) => {
                        view.items.retain(|item| item.id != id);
                        notice(
                            view.window,
                            cx,
                            t!("tunnel.deleteSuccess").to_string(),
                            NotificationType::Success,
                        );
                    }
                    Err(message) => notice(view.window, cx, message, NotificationType::Error),
                }
                cx.notify();
                if view.refresh_pending {
                    view.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn card(&self, item: &Tunnel, cx: &mut Context<Self>) -> Div {
        let id = item.id;
        let busy = self.loading || self.writing;
        let name = item.name.clone();
        let edit = item.clone();
        let muted = cx.theme().muted_foreground;
        let remote = if let Some(port) = item
            .remote_port
            .filter(|_| tunnel::uses_remote_port(&item.proxy_type))
        {
            Some(port.to_string())
        } else if tunnel::uses_domains(&item.proxy_type) {
            let domains = [item.custom_domains.as_deref(), item.subdomain.as_deref()]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(", ");
            (!domains.is_empty()).then_some(domains)
        } else {
            None
        };
        let local = if item.local_ip.contains(':') {
            format!("[{}]:{}", item.local_ip, item.local_port)
        } else {
            format!("{}:{}", item.local_ip, item.local_port)
        };
        let type_label = if tunnel::PROXY_TYPES.contains(&item.proxy_type.as_str()) {
            t!(format!("tunnel.types.{}", item.proxy_type)).to_string()
        } else {
            item.proxy_type.to_uppercase()
        };
        panel(cx)
            .flex()
            .flex_col()
            .min_w_0()
            .gap_3()
            .p_4()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(div().truncate().font_semibold().child(item.name.clone()))
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_1()
                            .child(
                                Button::new(("tunnel-edit", id as u64))
                                    .ghost()
                                    .small()
                                    .icon(IconName::Pencil)
                                    .accessibility_label(t!("tunnel.edit").to_string())
                                    .tooltip(t!("tunnel.edit").to_string())
                                    .disabled(busy)
                                    .on_click(cx.listener(
                                        move |view, _: &ClickEvent, window, cx| {
                                            view.open_form(Some(&edit), window, cx)
                                        },
                                    )),
                            )
                            .child(
                                Button::new(("tunnel-delete", id as u64))
                                    .ghost()
                                    .small()
                                    .icon(IconName::Trash)
                                    .accessibility_label(t!("tunnel.delete").to_string())
                                    .tooltip(t!("tunnel.delete").to_string())
                                    .disabled(busy)
                                    .on_click(cx.listener(move |_, _: &ClickEvent, window, cx| {
                                        let owner = cx.entity().downgrade();
                                        confirm_delete(
                                            t!("tunnel.delete").to_string(),
                                            t!("tunnel.deleteConfirm", name = name.as_str())
                                                .to_string(),
                                            window,
                                            cx,
                                            move |cx| {
                                                let _ = owner.update(cx, |view, cx| {
                                                    view.change(id, Change::Delete, cx)
                                                });
                                            },
                                        );
                                    })),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(Tag::info().child(type_label))
                    .when(item.pinned, |row| {
                        row.child(Tag::warning().child(t!("tunnel.pinned").to_string()))
                    })
                    .when(item.enabled, |row| {
                        row.child(Tag::success().child(t!("tunnel.enabled").to_string()))
                    }),
            )
            .child(
                v_flex()
                    .gap_1()
                    .text_sm()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_color(muted)
                                    .child(t!("tunnel.local").to_string()),
                            )
                            .child(div().truncate().child(local)),
                    )
                    .when_some(remote, |column, address| {
                        column.child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .text_color(muted)
                                        .child(t!("tunnel.remote").to_string()),
                                )
                                .child(div().truncate().child(address)),
                        )
                    }),
            )
            .when_some(item.remark.as_ref(), |card, remark| {
                card.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .line_clamp(2)
                        .child(remark.clone()),
                )
            })
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_4()
                    .text_sm()
                    .pt_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Switch::new(("tunnel-pin", id as u64))
                                    .checked(item.pinned)
                                    .disabled(busy)
                                    .accessibility_label(t!("tunnel.pinned").to_string())
                                    .on_change(cx.listener(move |view, value: &bool, _, cx| {
                                        view.change(id, Change::Pin(*value), cx)
                                    })),
                            )
                            .child(t!("tunnel.pinned").to_string()),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Switch::new(("tunnel-enable", id as u64))
                                    .checked(item.enabled)
                                    .disabled(busy)
                                    .accessibility_label(t!("tunnel.enabled").to_string())
                                    .on_change(cx.listener(move |view, value: &bool, _, cx| {
                                        view.change(id, Change::Enable(*value), cx)
                                    })),
                            )
                            .child(t!("tunnel.enabled").to_string()),
                    ),
            )
    }
}

impl Render for TunnelsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.loading || self.writing;
        let header = page_header(
            t!("menu.tunnels").to_string(),
            h_flex()
                .gap_2()
                .child(
                    Button::new("tunnel-refresh")
                        .icon(IconName::RefreshCw)
                        .label(t!("tunnel.refresh").to_string())
                        .loading(self.loading)
                        .disabled(busy)
                        .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.refresh(cx))),
                )
                .child(
                    Button::new("tunnel-add")
                        .primary()
                        .icon(IconName::Plus)
                        .label(t!("tunnel.add").to_string())
                        .disabled(busy || self.error.is_some())
                        .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                            view.open_form(None, window, cx)
                        })),
                ),
            cx,
        );
        let columns = grid_columns(window);
        let mut body = v_flex().gap_3().w_full().p_5();
        if let Some(error) = &self.error {
            body = body.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(error.clone()),
            );
        }
        let mut grid = div().grid().grid_cols(columns).gap_4().w_full();
        if self.items.is_empty() && self.loading {
            grid = grid.children(
                (0..columns).map(|_| panel(cx).p_4().child(Skeleton::new().w_full().h(px(96.)))),
            );
        } else if self.items.is_empty() && self.error.is_none() {
            body = body.child(
                div()
                    .py_16()
                    .text_center()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("tunnel.empty").to_string()),
            );
        } else {
            for item in &self.items {
                grid = grid.child(self.card(item, cx));
            }
        }
        v_flex().size_full().gap_3().child(header).child(
            panel(cx)
                .id("tunnel-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(body.child(grid)),
        )
    }
}
