use std::cell::Cell;

use claveso_core::format as fmt;
use opentui::prelude::*;

use crate::screens::{Action, Row};
use crate::state::{AppState, Focus, Route};
use crate::theme::{Palette, metrics};

pub(crate) struct Sidebar {
    pub(crate) panel: View,
    pub(crate) list: Select,
    pub(crate) footer: Text,
    last_route: Cell<Option<Route>>,
}

impl Sidebar {
    pub(crate) fn build(app: &App) -> Self {
        let list = Select::new(app)
            .show_description(false)
            .show_indicator(true)
            .grow(1.0);
        let footer = Text::new(app, "").height(2);
        let panel = View::new(app)
            .width(metrics::SIDEBAR_W)
            .border(BorderStyle::Single)
            .title(" claveso ")
            .padding_x(1)
            .child(&list)
            .child(&footer);
        Self {
            panel,
            list,
            footer,
            last_route: Cell::new(None),
        }
    }

    pub(crate) fn style(&self, p: Palette) {
        self.panel
            .bg(p.panel)
            .border_color(p.line)
            .focus_border_color(p.accent);
        self.list
            .colors(p.soft, p.panel)
            .focused_colors(p.fg, p.panel);
    }

    pub(crate) fn render(&self, state: &AppState, rows: &[Row]) {
        let p = state.palette();
        let selected = self.list.selected();
        self.list.options(rows.iter().map(Row::option));
        let active = rows
            .iter()
            .position(|row| row.action == Action::Go(state.route));
        let focused = state.focus == Focus::Sidebar;
        // Follow the route only when it changes, so a mouse selection survives core refreshes.
        let route_changed = self.last_route.replace(Some(state.route)) != Some(state.route);
        let target = match active {
            Some(idx) if route_changed && !focused => idx,
            _ => selected.min(rows.len().saturating_sub(1)),
        };
        self.list.select(target);
        let marked = focused || active.is_some();
        self.list.show_indicator(marked);
        if marked {
            self.list.selected_colors(p.fg, p.well);
        } else {
            self.list.selected_colors(p.soft, p.panel);
        }
        let playback = &state.snapshot.playback;
        let l = state.snapshot.ui.locale();
        self.footer.set_text(vec![
            "● ".fg(p.accent),
            format!("{}\n", fmt::audio_quality(l, &playback.audio_quality)).fg(p.soft),
            format!(
                "ReplayGain {}",
                fmt::replay_gain_mode(l, playback.replay_gain_mode)
            )
            .fg(p.faint),
        ]);
    }
}

pub(crate) fn rows(state: &AppState) -> Vec<Row> {
    let lib = &state.library;
    let l = state.snapshot.ui.locale();
    let caret = if state.playlists_expanded {
        "▾"
    } else {
        "▸"
    };
    let mut rows = vec![
        Row::new(
            format!("+ {}", l.t("common.new_playlist")),
            "",
            Action::NewPlaylist,
        ),
        Row::new(
            format!(
                "{caret} {}  {}",
                l.t("common.playlists"),
                lib.playlists_total
            ),
            "",
            Action::Go(Route::Playlists),
        ),
    ];
    if state.playlists_expanded {
        rows.extend(
            lib.playlists
                .iter()
                .take(metrics::SIDEBAR_PLAYLIST_LIMIT)
                .map(|pl| {
                    Row::new(
                        format!("   {}", pl.name),
                        "",
                        Action::Go(Route::PlaylistDetail(pl.id)),
                    )
                    .playlist(pl.id)
                }),
        );
    }
    rows.push(Row::new(
        format!("{}  {}", l.t("common.albums"), lib.albums_total),
        "",
        Action::Go(Route::Albums),
    ));
    rows.push(Row::new(
        format!("{}  {}", l.t("common.artists"), lib.artists_total),
        "",
        Action::Go(Route::Artists),
    ));
    rows.push(Row::new(
        format!("{}  {}", l.t("common.tracks"), lib.tracks_total),
        "",
        Action::Go(Route::Tracks),
    ));
    rows.push(Row::new(
        format!("{}  {}", l.t("common.favorites"), lib.favorites_total),
        "",
        Action::Go(Route::Favorites),
    ));
    rows.push(Row::new(
        l.t("common.history"),
        "",
        Action::Go(Route::History),
    ));
    rows
}
