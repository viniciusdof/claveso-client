mod actions;
mod keys;
mod wire;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use claveso_core::{Command, CoreHandle, WakeupCallback};
use opentui::prelude::*;

use crate::overlays::{self, OverlayBody};
use crate::screens::{self, Row};
use crate::shell::{Widgets, sidebar};
use crate::state::{AppState, Focus, Modal, Overlay, Popover, ViewKey};
use crate::theme::{Palette, ThemeVariant};
use wire::wire;

const TICK: Duration = Duration::from_millis(250);
const SCRUB_SETTLE: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy)]
pub(crate) struct CoreWakeup;

/// Coalesces core wakeups into at most one pending UI message.
pub(crate) fn build_wakeup(proxy: AppProxy) -> (WakeupCallback, Arc<AtomicBool>) {
    let pending = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&pending);
    let callback: WakeupCallback = Arc::new(move || {
        if !flag.swap(true, Ordering::AcqRel) {
            let _ = proxy.send(CoreWakeup);
        }
    });
    (callback, pending)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusTarget {
    Sidebar,
    Main,
    Search,
    Filter,
    OverlayList,
    SignIn,
    Prompt,
}

/// Render-side memory that is not app state: what was last applied to the widgets.
struct Applied {
    theme: Cell<Option<ThemeVariant>>,
    overlay: Cell<Option<Overlay>>,
    lyric_line: Cell<Option<usize>>,
    view_key: RefCell<Option<ViewKey>>,
}

pub(crate) struct TuiApp {
    pub(crate) app: App,
    pub(crate) state: RefCell<AppState>,
    pub(crate) widgets: Widgets,
    applied: Applied,
}

pub(crate) fn mount(
    app: &App,
    core: CoreHandle,
    pending_wakeup: Arc<AtomicBool>,
    remote_mode: bool,
    theme: ThemeVariant,
) -> Rc<TuiApp> {
    let tui = Rc::new(TuiApp {
        app: app.clone(),
        state: RefCell::new(AppState::new(core, remote_mode, theme)),
        widgets: Widgets::build(app),
        applied: Applied {
            theme: Cell::new(None),
            overlay: Cell::new(None),
            lyric_line: Cell::new(None),
            view_key: RefCell::new(None),
        },
    });
    wire(&tui);

    let t = Rc::clone(&tui);
    app.on_message(move |_cx, _: &CoreWakeup| {
        pending_wakeup.store(false, Ordering::Release);
        t.sync_from_core();
    });
    let t = Rc::clone(&tui);
    let _ = app.set_interval(TICK, move |_cx| t.tick());

    tui.sync_from_core();
    tui
}

impl TuiApp {
    pub(crate) fn sync_from_core(&self) {
        self.state.borrow_mut().poll_core();
        self.refresh();
    }

    fn tick(&self) {
        let (expired, scrub) = {
            let mut state = self.state.borrow_mut();
            let expired = state.clear_expired_banner();
            let scrub = match state.scrub {
                Some((ms, at)) if at.elapsed() >= SCRUB_SETTLE => {
                    state.scrub = None;
                    Some(ms)
                }
                _ => None,
            };
            (expired, scrub)
        };
        if let Some(position_ms) = scrub {
            self.state.borrow().dispatch(Command::Seek { position_ms });
        }
        let state = self.state.borrow();
        self.widgets.player.render(&state);
        if matches!(state.route, crate::state::Route::SongDetail(_)) {
            self.widgets.main.render(&state, &screens::view(&state));
        }
        if state.popover == Some(Popover::Lyrics) {
            let view = overlays::view(&state);
            let line = view.as_ref().and_then(|v| match &v.body {
                OverlayBody::List { highlight, .. } => *highlight,
                _ => None,
            });
            if line != self.applied.lyric_line.get() {
                self.applied.lyric_line.set(line);
                self.widgets
                    .overlay
                    .render(state.snapshot.ui.locale(), view.as_ref(), false, true);
            }
        }
        if expired {
            self.widgets.main.render(&state, &screens::view(&state));
        }
    }

    /// Re-renders every region from state; widgets only ever change here or in `tick`.
    pub(crate) fn refresh(&self) {
        let state = self.state.borrow();
        let key = state.view_key();
        if self.applied.view_key.borrow().as_ref() == Some(&key) {
            let last = self.widgets.main.list.option_count().saturating_sub(1);
            let index = state.selected.min(last);
            if self.widgets.main.list.selected() != index {
                self.widgets.main.list.select(index);
            }
            return;
        }
        *self.applied.view_key.borrow_mut() = Some(key);
        let started = std::time::Instant::now();
        if self.applied.theme.get() != Some(state.theme) {
            self.applied.theme.set(Some(state.theme));
            self.widgets.style(&self.app, Palette::new(state.theme));
        }
        self.widgets.top.render(&state);
        self.widgets.sidebar.render(&state, &sidebar::rows(&state));
        self.widgets.main.render(&state, &screens::view(&state));
        self.widgets.player.render(&state);

        let overlay = state.overlay();
        let opened = overlay != self.applied.overlay.get();
        self.applied.overlay.set(overlay);
        let view = overlays::view(&state);
        if opened {
            self.applied.lyric_line.set(None);
            if matches!(view.as_ref().map(|v| &v.body), Some(OverlayBody::SignIn)) {
                self.widgets.overlay.pass.set_value("");
            }
        }
        self.widgets
            .overlay
            .render(state.snapshot.ui.locale(), view.as_ref(), opened, false);

        let target = match overlay {
            Some(Overlay::Modal(Modal::SignIn)) => FocusTarget::SignIn,
            Some(Overlay::Modal(
                Modal::NewPlaylist
                | Modal::RenamePlaylist(_)
                | Modal::Filters
                | Modal::SmartPrompt
                | Modal::ImportPlaylist
                | Modal::ExportPlaylist(_)
                | Modal::Invite,
            )) => FocusTarget::Prompt,
            Some(_) => FocusTarget::OverlayList,
            None => match state.focus {
                Focus::Sidebar => FocusTarget::Sidebar,
                Focus::Main => FocusTarget::Main,
                Focus::Search => FocusTarget::Search,
                Focus::Filter => FocusTarget::Filter,
            },
        };
        drop(state);
        // Lists are only focusable once they have rows, so focus is re-asserted every refresh.
        let w = &self.widgets;
        let focused = self.app.focused();
        let is = |widget: &Input| focused.as_ref().is_some_and(|f| f.is(widget));
        let done = match target {
            FocusTarget::Sidebar => focused.as_ref().is_some_and(|f| f.is(&w.sidebar.list)),
            FocusTarget::Main => focused.as_ref().is_some_and(|f| f.is(&w.main.list)),
            FocusTarget::OverlayList => focused.as_ref().is_some_and(|f| f.is(&w.overlay.list)),
            FocusTarget::Search => is(&w.top.search),
            FocusTarget::Filter => is(&w.main.filter),
            FocusTarget::SignIn => w.overlay.inputs().iter().any(|input| is(input)),
            FocusTarget::Prompt => is(&w.overlay.prompt_input),
        };
        if !done {
            match target {
                FocusTarget::Sidebar => self.app.focus(&w.sidebar.list),
                FocusTarget::Main => self.app.focus(&w.main.list),
                FocusTarget::Search => self.app.focus(&w.top.search),
                FocusTarget::Filter => self.app.focus(&w.main.filter),
                FocusTarget::OverlayList => self.app.focus(&w.overlay.list),
                FocusTarget::SignIn => self.app.focus(&w.overlay.url),
                FocusTarget::Prompt => self.app.focus(&w.overlay.prompt_input),
            }
        }
        tracing::trace!(
            elapsed_ms = started.elapsed().as_secs_f64() * 1_000.0,
            "tui refresh"
        );
    }

    pub(super) fn with_state(&self, f: impl FnOnce(&mut AppState)) {
        f(&mut self.state.borrow_mut());
        self.refresh();
    }

    pub(super) fn selected_main_row(&self) -> Option<Row> {
        let state = self.state.borrow();
        let view = screens::view(&state);
        view.rows.get(self.widgets.main.list.selected()).cloned()
    }

    pub(super) fn selected_overlay_row(&self) -> Option<Row> {
        let state = self.state.borrow();
        let view = overlays::view(&state)?;
        view.rows()
            .get(self.widgets.overlay.list.selected())
            .cloned()
    }
}
