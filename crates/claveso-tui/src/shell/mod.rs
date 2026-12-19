mod main_pane;
mod overlay;
mod player_bar;
pub(crate) mod sidebar;
mod top_bar;
pub(crate) mod waveform;

use opentui::prelude::*;

pub(crate) use self::main_pane::MainPane;
pub(crate) use self::overlay::OverlayBox;
pub(crate) use self::player_bar::PlayerBar;
pub(crate) use self::sidebar::Sidebar;
pub(crate) use self::top_bar::TopBar;
use crate::theme::Palette;

/// Every retained widget, grouped by shell region like `claveso-desktop/src/shell`.
pub(crate) struct Widgets {
    pub(crate) root: View,
    pub(crate) top: TopBar,
    pub(crate) sidebar: Sidebar,
    pub(crate) main: MainPane,
    pub(crate) player: PlayerBar,
    pub(crate) overlay: OverlayBox,
}

impl Widgets {
    pub(crate) fn build(app: &App) -> Self {
        let top = TopBar::build(app);
        let sidebar = Sidebar::build(app);
        let main = MainPane::build(app);
        let player = PlayerBar::build(app);
        let overlay = OverlayBox::build(app);
        let body = View::new(app)
            .row()
            .grow(1.0)
            .gap(1)
            .child(&sidebar.panel)
            .child(&main.panel);
        let root = View::new(app)
            .grow(1.0)
            .padding_x(1)
            .child(&top.bar)
            .child(&body)
            .child(&player.bar);
        app.root().add(&root);
        app.root().add(&overlay.layer);
        Self {
            root,
            top,
            sidebar,
            main,
            player,
            overlay,
        }
    }

    /// Applies every palette-derived color; the only place colors are set outside per-frame state.
    pub(crate) fn style(&self, app: &App, p: Palette) {
        app.set_theme(p.to_opentui_theme());
        app.root().bg(p.bg);
        self.root.bg(p.bg);
        self.top.style(p);
        self.sidebar.style(p);
        self.main.style(p);
        self.player.style(p);
        self.overlay.style(p);
    }

    pub(crate) fn text_inputs(&self) -> [&Input; 7] {
        let [url, user, pass, label] = self.overlay.inputs();
        [
            &self.top.search,
            &self.main.filter,
            url,
            user,
            pass,
            label,
            &self.overlay.prompt_input,
        ]
    }
}
