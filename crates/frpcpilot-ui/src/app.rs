//! 最小应用外壳：标题栏 + 左侧导航 + 主内容区。
//!

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use rust_i18n::t;

use crate::dashboard::DashboardView;
use crate::downloads::DownloadsView;
use crate::onboarding;
use crate::servers::ServersView;
use crate::settings::SettingsView;
use crate::theme;
use crate::tunnels::TunnelsView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavPage {
    Dashboard,
    Servers,
    Tunnels,
    Downloads,
    Settings,
}

impl NavPage {
    const ALL: [NavPage; 5] = [
        Self::Dashboard,
        Self::Servers,
        Self::Tunnels,
        Self::Downloads,
        Self::Settings,
    ];

    fn label(self) -> String {
        match self {
            Self::Dashboard => t!("menu.dashboard").to_string(),
            Self::Servers => t!("menu.servers").to_string(),
            Self::Tunnels => t!("menu.tunnels").to_string(),
            Self::Downloads => t!("menu.download").to_string(),
            Self::Settings => t!("menu.setting").to_string(),
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Dashboard => IconName::LayoutDashboard,
            Self::Servers => IconName::Server,
            Self::Tunnels => IconName::Waypoints,
            Self::Downloads => IconName::Download,
            Self::Settings => IconName::Settings,
        }
    }

    fn element_id(self) -> &'static str {
        match self {
            Self::Dashboard => "nav-dashboard",
            Self::Servers => "nav-servers",
            Self::Tunnels => "nav-tunnels",
            Self::Downloads => "nav-downloads",
            Self::Settings => "nav-settings",
        }
    }
}

pub struct AppRoot {
    active: NavPage,
    dashboard: Entity<DashboardView>,
    servers: Entity<ServersView>,
    tunnels: Option<Entity<TunnelsView>>,
    downloads: Option<Entity<DownloadsView>>,
    settings: Option<Entity<SettingsView>>,
}

impl AppRoot {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let servers = cx.new(|cx| ServersView::new(window, cx));
        let dashboard = cx.new(|cx| DashboardView::new(window, cx));
        crate::window_close::install(window, cx);
        window
            .observe_window_appearance(|_, cx| {
                if cx
                    .global::<crate::Services>()
                    .preferences
                    .get(frpcpilot_core::prefs::keys::THEME)
                    .as_deref()
                    == Some("system")
                {
                    theme::apply(cx, theme::ThemeMode::System);
                }
            })
            .detach();
        Self {
            active: NavPage::Dashboard,
            dashboard,
            servers,
            tunnels: None,
            downloads: None,
            settings: None,
        }
    }

    pub(crate) fn navigate(&mut self, page: NavPage, window: &mut Window, cx: &mut Context<Self>) {
        if self.active == page {
            return;
        }
        if self.active == NavPage::Dashboard || page == NavPage::Dashboard {
            self.dashboard.update(cx, |view, cx| {
                view.set_visible(page == NavPage::Dashboard, window, cx)
            });
        }
        match page {
            NavPage::Tunnels if self.tunnels.is_none() => {
                self.tunnels = Some(cx.new(|cx| TunnelsView::new(window, cx)))
            }
            NavPage::Downloads if self.downloads.is_none() => {
                self.downloads = Some(cx.new(|cx| DownloadsView::new(window, cx)))
            }
            NavPage::Settings => {
                let owner = cx.entity().downgrade();
                let settings = self
                    .settings
                    .get_or_insert_with(|| cx.new(|cx| SettingsView::new(owner, window, cx)));
                settings.update(cx, |view, cx| view.entered(window, cx));
            }
            _ => {}
        }
        self.active = page;
        cx.notify();
    }

    pub(crate) fn replay_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(NavPage::Servers, window, cx);
        onboarding::replay(cx.entity().downgrade(), window, cx);
    }

    pub(crate) fn language_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(downloads) = &self.downloads {
            downloads.update(cx, |page, cx| page.language_changed(window, cx));
        }
        crate::window_close::language_changed(cx);
        cx.notify();
    }
}

impl Render for AppRoot {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = theme::tokens(cx);
        let background = cx.theme().background;
        let foreground = cx.theme().foreground;
        let primary = cx.theme().primary;
        let muted_foreground = cx.theme().muted_foreground;
        let border_color = cx.theme().border.opacity(0.6);
        let list_active = cx.theme().list_active;
        let list_hover = cx.theme().list_hover;

        let mut sidebar = v_flex()
            .w(px(200.))
            .h_full()
            .flex_shrink_0()
            .gap_1()
            .p_3()
            .rounded(px(tokens.radius))
            .bg(tokens.card_fill(false))
            .border_1()
            .border_color(border_color)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_2()
                    .mb_2()
                    .child(Icon::new(IconName::Server).text_color(primary))
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .child(t!("app.name").to_string()),
                    ),
            );

        for page in NavPage::ALL {
            let selected = self.active == page;
            let item_text = if selected { primary } else { foreground };
            let item_icon = if selected { primary } else { muted_foreground };
            let hover_bg = if selected { list_active } else { list_hover };

            sidebar = sidebar.child(
                h_flex()
                    .id(page.element_id())
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(tokens.radius))
                    .cursor_pointer()
                    .text_sm()
                    .text_color(item_text)
                    .when(selected, |this| this.bg(list_active))
                    .hover(move |style| style.bg(hover_bg))
                    .child(Icon::new(page.icon()).text_color(item_icon))
                    .child(div().child(page.label()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.navigate(page, window, cx)
                    })),
            );
        }

        let page = match self.active {
            NavPage::Dashboard => Some(self.dashboard.clone().into_any_element()),
            NavPage::Servers => Some(self.servers.clone().into_any_element()),
            NavPage::Tunnels => self.tunnels.clone().map(IntoElement::into_any_element),
            NavPage::Downloads => self.downloads.clone().map(IntoElement::into_any_element),
            NavPage::Settings => self.settings.clone().map(IntoElement::into_any_element),
        };
        let main = page.unwrap_or_else(|| {
            let title = self.active.label();
            let icon = self.active.icon();
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .rounded(px(tokens.radius))
                .bg(tokens.card_fill(false))
                .border_1()
                .border_color(border_color)
                .child(Icon::new(icon).text_color(muted_foreground))
                .child(div().text_lg().font_semibold().child(title))
                .child(
                    div()
                        .text_sm()
                        .text_color(muted_foreground)
                        .child(t!("common.developing").to_string()),
                )
                .into_any_element()
        });

        let appearance = cx.global::<theme::Appearance>();
        let image = appearance.image(appearance.background);
        div()
            .relative()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .flex()
            .flex_col()
            .when_some(image, |root, source| {
                root.child(
                    img(source)
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .child(div().absolute().inset_0().bg(theme::overlay_color(cx)))
            })
            .child(
                TitleBar::new()
                    .on_close_window(|_, window, cx| crate::window_close::request(window, cx))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t!("app.name").to_string()),
                    ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap_3()
                    .px_3()
                    .pt_4()
                    .pb_3()
                    .child(sidebar)
                    .child(div().flex_1().min_w_0().h_full().child(main)),
            )
    }
}
