use std::rc::Rc;
use std::time::Instant;

use opentui::prelude::*;

use super::TuiApp;
use crate::input::{self, KeyAction};
use crate::overlays;
use crate::screens;
use crate::state::{Focus, Popover, Route};

pub(super) fn wire(tui: &Rc<TuiApp>) {
    let w = &tui.widgets;
    let t = Rc::clone(tui);
    w.sidebar
        .list
        .on_select(move |_cx, idx, _| t.activate_sidebar(idx));
    let t = Rc::clone(tui);
    w.main.list.on_change(move |_cx, idx, _| {
        t.with_state(|s| {
            s.selected = idx;
            s.maybe_load_more_tracks();
        });
    });
    let t = Rc::clone(tui);
    w.main.list.on_select(move |_cx, idx, _| {
        let action = {
            let state = t.state.borrow();
            screens::view(&state)
                .rows
                .get(idx)
                .map(|r| r.action.clone())
        };
        if let Some(action) = action {
            t.activate(action);
        }
    });
    let t = Rc::clone(tui);
    w.main.tabs.on_change(move |_cx, idx, _| t.select_tab(idx));
    let t = Rc::clone(tui);
    w.main.filter.on_change(move |_cx, text| {
        t.with_state(|s| {
            text.clone_into(&mut s.page_filter);
            s.selected = 0;
        });
    });
    let t = Rc::clone(tui);
    w.main
        .filter
        .on_submit(move |_cx, _| t.with_state(|s| s.focus = Focus::Main));
    let t = Rc::clone(tui);
    w.overlay.list.on_select(move |_cx, idx, _| {
        let action = {
            let state = t.state.borrow();
            overlays::view(&state).and_then(|v| v.rows().get(idx).map(|r| r.action.clone()))
        };
        if let Some(action) = action {
            t.activate(action);
        }
    });
    let t = Rc::clone(tui);
    w.top
        .search
        .on_submit(move |_cx, query| t.with_state(|s| s.submit_search(query)));
    let [url, user, pass, label] = w.overlay.inputs();
    let t = Rc::clone(tui);
    url.on_submit(move |_cx, _| t.app.focus(&t.widgets.overlay.user));
    let t = Rc::clone(tui);
    user.on_submit(move |_cx, _| t.app.focus(&t.widgets.overlay.pass));
    let t = Rc::clone(tui);
    pass.on_submit(move |_cx, _| t.submit_sign_in());
    let t = Rc::clone(tui);
    label.on_submit(move |_cx, _| t.submit_sign_in());
    let t = Rc::clone(tui);
    w.overlay.prompt_input.on_submit(move |_cx, value| {
        t.with_state(|s| {
            if s.modal == Some(crate::state::Modal::Filters) {
                s.apply_library_filters(value);
            } else if s.modal == Some(crate::state::Modal::SmartPrompt) {
                s.submit_smart_prompt(value);
            } else if s.modal == Some(crate::state::Modal::Invite) {
                s.submit_invite(value);
            } else if s.modal == Some(crate::state::Modal::ImportPlaylist) {
                s.submit_import_path(value);
            } else if let Some(crate::state::Modal::ExportPlaylist(id)) = s.modal {
                s.submit_export_path(id, value);
            } else {
                s.submit_playlist_name(value);
            }
        });
    });
    let t = Rc::clone(tui);
    w.player.progress.on_change(move |_cx, ms| {
        if ms.is_finite() && ms >= 0.0 {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "slider value is clamped to non-negative track milliseconds"
            )]
            let target = ms as u64;
            t.state.borrow_mut().scrub = Some((target, Instant::now()));
        }
    });
    wire_waveform(tui);
    wire_clicks(tui);

    let t = Rc::clone(tui);
    tui.app
        .on_key_capture(move |cx, key| t.handle_key_capture(cx, key));
    let t = Rc::clone(tui);
    tui.app.on_key(move |cx, key| t.handle_key(cx, key));
}

fn wire_waveform(tui: &Rc<TuiApp>) {
    let t = Rc::clone(tui);
    tui.widgets.player.waveform.update(move |bar| {
        let t = Rc::clone(&t);
        bar.on_scrub(move |ratio| {
            let mut state = t.state.borrow_mut();
            let dur_ms = state
                .snapshot
                .now_playing
                .track
                .as_ref()
                .map_or(0, claveso_core::format::track_duration_ms);
            if dur_ms == 0 {
                return;
            }
            let seconds = f64::from(u32::try_from(dur_ms).unwrap_or(u32::MAX).max(1));
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "waveform ratio is clamped to 0..=1 and maps to non-negative milliseconds"
            )]
            let target = (ratio.clamp(0.0, 1.0) * seconds).round() as u64;
            state.scrub = Some((target.min(dur_ms), Instant::now()));
        });
    });
}

fn click(tui: &Rc<TuiApp>, widget: &Text, action: impl Fn(&TuiApp) + 'static) {
    let t = Rc::clone(tui);
    widget.on_mouse(move |_cx, ev| {
        if matches!(ev.kind, MouseEventKind::Down(MouseButton::Left)) {
            action(&t);
        }
    });
}

fn click_key(tui: &Rc<TuiApp>, widget: &Text, action: KeyAction) {
    click(tui, widget, move |t| {
        t.with_state(|s| {
            input::run_global(s, action);
        });
    });
}

fn wire_clicks(tui: &Rc<TuiApp>) {
    let w = &tui.widgets;
    click_key(tui, &w.player.play, KeyAction::TogglePlay);
    click_key(tui, &w.player.prev, KeyAction::Previous);
    click_key(tui, &w.player.next, KeyAction::Next);
    click_key(tui, &w.player.shuffle, KeyAction::Shuffle);
    click_key(tui, &w.player.repeat, KeyAction::Repeat);
    click_key(tui, &w.player.volume, KeyAction::Popover(Popover::Volume));
    click_key(tui, &w.player.lyrics, KeyAction::Popover(Popover::Lyrics));
    click_key(tui, &w.player.queue, KeyAction::Popover(Popover::Queue));
    click_key(tui, &w.player.devices, KeyAction::Popover(Popover::Devices));
    click_key(tui, &w.top.home, KeyAction::Go(Route::Home));
    click_key(tui, &w.top.profile, KeyAction::Popover(Popover::Profile));
    click_key(tui, &w.top.help, KeyAction::Help);
    click(tui, &w.top.back, |t| {
        t.with_state(|s| {
            s.navigate_back();
        });
    });
    click(tui, &w.player.add, |t| {
        t.with_state(|s| {
            let track = s.current_track_id();
            s.start_add_to_playlist(track.into_iter().collect());
        });
    });
    click(tui, &w.player.info, |t| {
        t.with_state(|s| {
            if let Some(id) = s.current_track_id() {
                s.navigate(Route::SongDetail(id));
            }
        });
    });
}
