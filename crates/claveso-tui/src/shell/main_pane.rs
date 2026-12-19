use opentui::prelude::*;

use crate::screens::{Row, ScreenView};
use crate::state::{AppState, Banner, Focus};
use crate::theme::{Palette, metrics};

pub(crate) struct MainPane {
    pub(crate) panel: View,
    pub(crate) banner: Text,
    pub(crate) subtitle: Text,
    pub(crate) tabs: TabSelect,
    pub(crate) intro: Text,
    pub(crate) filter: Input,
    pub(crate) list: Select,
    pub(crate) hints: Text,
}

impl MainPane {
    pub(crate) fn build(app: &App) -> Self {
        let banner = Text::new(app, "").height(1).truncate(true).visible(false);
        let subtitle = Text::new(app, "").truncate(true);
        let tabs = TabSelect::new(app)
            .show_description(false)
            .visible(false)
            .height(2);
        let intro = Text::new(app, "")
            .visible(false)
            .max_height(metrics::INTRO_MAX_H);
        let filter = Input::new(app).height(1).visible(false);
        let list = Select::new(app)
            .show_description(true)
            .show_indicator(true)
            .show_scroll_indicator(true)
            .grow(1.0);
        let hints = Text::new(app, "").height(1).truncate(true);
        let panel = View::new(app)
            .grow(1.0)
            .border(BorderStyle::Single)
            .padding_x(1)
            .gap(1)
            .child(&banner)
            .child(&subtitle)
            .child(&tabs)
            .child(&intro)
            .child(&filter)
            .child(&list)
            .child(&hints);
        Self {
            panel,
            banner,
            subtitle,
            tabs,
            intro,
            filter,
            list,
            hints,
        }
    }

    pub(crate) fn style(&self, p: Palette) {
        self.panel
            .bg(p.panel)
            .border_color(p.line)
            .focus_border_color(p.accent);
        self.subtitle.fg(p.soft);
        self.intro.fg(p.soft);
        self.hints.fg(p.faint);
        self.filter
            .colors(p.fg, p.well)
            .focused_colors(p.fg, p.well)
            .placeholder_color(p.faint);
        self.tabs
            .colors(p.faint, p.panel)
            .focused_colors(p.fg, p.panel)
            .selected_colors(p.fg, p.well);
        self.list
            .colors(p.fg, p.panel)
            .focused_colors(p.fg, p.panel)
            .selected_colors(p.fg, p.well)
            .description_colors(p.faint, p.soft);
    }

    pub(crate) fn render(&self, state: &AppState, view: &ScreenView) {
        let p = state.palette();
        let l = state.snapshot.ui.locale();
        self.panel.title(format!(" {} ", view.title));
        self.filter
            .placeholder(format!("f  {}", l.t("common.search_in_album")));
        self.hints.set_text(format!(
            "[Tab] {}  [/] {}  [Space] {}  [L] {}  [Q] {}  [D] {}  [P] {}  [?] {}",
            l.t("tui.main.panes"),
            l.t("common.search"),
            l.t("common.play"),
            l.t("common.lyrics"),
            l.t("common.queue"),
            l.t("common.devices"),
            l.t("common.profile"),
            l.t("common.help"),
        ));
        self.subtitle.set_text(view.subtitle.clone());

        let banner = match &state.banner {
            Some((Banner::Error(msg), _)) => Some((msg.clone(), p.warn)),
            _ => match (&state.snapshot.playback.last_error, &state.banner) {
                (Some(err), _) => Some((
                    l.t("common.playback_error").arg("error", err).to_string(),
                    p.warn,
                )),
                (None, Some((Banner::Info(msg), _))) => Some((msg.clone(), p.ok)),
                (None, _) => None,
            },
        };
        match banner {
            Some((msg, color)) => {
                self.banner.set_text(msg).fg(color).visible(true);
            }
            None => {
                self.banner.visible(false);
            }
        }

        match &view.tabs {
            Some(tabs) => {
                self.tabs
                    .options(tabs.labels.iter().map(String::as_str))
                    .select(tabs.selected)
                    .visible(true);
            }
            None => {
                self.tabs.visible(false);
            }
        }
        match &view.intro {
            Some(text) => {
                self.intro.set_text(text.clone()).visible(true);
            }
            None => {
                self.intro.visible(false);
            }
        }
        let show_filter =
            view.filterable && (state.focus == Focus::Filter || !state.page_filter.is_empty());
        self.filter.visible(show_filter);

        self.list.visible(!view.rows.is_empty());
        let has_desc = view.rows.iter().any(|row| !row.desc.is_empty());
        self.list
            .show_description(has_desc)
            .options(view.rows.iter().map(Row::option));
        self.list
            .select(state.selected.min(view.rows.len().saturating_sub(1)));
    }
}
