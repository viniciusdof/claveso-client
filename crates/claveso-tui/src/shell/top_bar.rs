use claveso_core::format as fmt;
use claveso_core::{AuthState, ConnectStatus};
use opentui::prelude::*;

use crate::state::AppState;
use crate::theme::{Palette, metrics};

pub(crate) struct TopBar {
    pub(crate) bar: View,
    pub(crate) home: Text,
    pub(crate) search: Input,
    pub(crate) back: Text,
    pub(crate) status: Text,
    pub(crate) profile: Text,
    pub(crate) help: Text,
}

impl TopBar {
    pub(crate) fn build(app: &App) -> Self {
        let home = Text::new(app, "claveso").bold();
        let search = Input::new(app).width(metrics::SEARCH_W).height(1);
        let back = Text::new(app, "").visible(false);
        let status = Text::new(app, "");
        let profile = Text::new(app, "[?]");
        let help = Text::new(app, "");
        let left = View::new(app)
            .row()
            .gap(2)
            .align_items(Align::Center)
            .child(&home)
            .child(&search)
            .child(&back);
        let right = View::new(app)
            .row()
            .gap(2)
            .align_items(Align::Center)
            .child(&status)
            .child(&profile)
            .child(&help);
        let bar = View::new(app)
            .row()
            .justify(Justify::SpaceBetween)
            .align_items(Align::Center)
            .height(metrics::TOP_BAR_H)
            .padding_x(1)
            .border(BorderStyle::Single)
            .child(&left)
            .child(&right);
        Self {
            bar,
            home,
            search,
            back,
            status,
            profile,
            help,
        }
    }

    pub(crate) fn style(&self, p: Palette) {
        self.bar.bg(p.panel).border_color(p.line);
        self.search
            .colors(p.fg, p.well)
            .focused_colors(p.fg, p.well)
            .placeholder_color(p.faint);
        self.back.fg(p.faint);
        self.help.fg(p.faint);
    }

    pub(crate) fn render(&self, state: &AppState) {
        let p = state.palette();
        let snap = &state.snapshot;
        let l = snap.ui.locale();
        self.home.fg(p.fg);
        self.search
            .placeholder(format!("/ {}", l.t("common.search_placeholder")));
        self.back
            .set_text(format!("[‹ {}]", l.t("common.back")))
            .visible(!state.history_stack.is_empty());
        self.help.set_text(format!("[? {}]", l.t("common.help")));
        let status_color = match snap.connect.status {
            ConnectStatus::Connected => p.ok,
            ConnectStatus::Connecting | ConnectStatus::Reconnecting => p.accent,
            ConnectStatus::Disconnected | ConnectStatus::Closed => p.faint,
        };
        let mut status = Vec::new();
        if state.remote_mode {
            status.push(format!("{}  ", l.t("tui.top.remote")).fg(p.warn).bold());
        }
        // Connected is the steady state and signed out has no link; only a degraded link is worth the space.
        if matches!(snap.auth, AuthState::SignedIn { .. })
            && snap.connect.status != ConnectStatus::Connected
        {
            status.push(
                format!("◉ {}", fmt::connect_status(l, snap.connect.status)).fg(status_color),
            );
        }
        self.status.set_text(status);
        let name = match &snap.auth {
            AuthState::SignedIn { user, .. } => user.username.clone(),
            AuthState::SigningIn { .. } => l.t("common.signing_in_short").to_string(),
            AuthState::SignedOut => l.t("common.sign_in_short").to_string(),
        };
        self.profile.set_text(format!("[{name} ▾]")).fg(p.soft);
    }
}
