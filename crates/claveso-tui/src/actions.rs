use claveso_core::protocol::{ArtistListQuery, ListQuery, PageQuery, SearchQuery};
use claveso_core::{AppSnapshot, AuthState, Command, Event, SecretString};
use opentui::prelude::*;

use crate::state::{
    AlbumTab, ArtistTab, FocusArea, MainAction, Modal, ModalAction, Route, SidebarAction,
    next_repeat_mode, now_unix_ms, slugify_profile_id,
};
use crate::ui::TuiApp;

pub(crate) fn drain_core_events(tui: &TuiApp) {
    while let Some(event) = tui.events.try_recv() {
        let mut state = tui.state.borrow_mut();
        let is_playlist_update = matches!(event, Event::PlaylistUpdated { .. });
        match event {
            Event::AlbumsLoaded { page, .. } => {
                state.albums = page.items;
            }
            Event::AlbumLoaded { detail, .. } => {
                state.remember_tracks(&detail.tracks);
                state.current_album = Some(*detail);
            }
            Event::ArtistsLoaded { page, .. } => {
                state.artists = page.items;
            }
            Event::ArtistLoaded { detail, .. } => {
                state.current_artist = Some(*detail);
            }
            Event::TrackLoaded { track, .. } => {
                state.track_cache.insert(track.id, *track);
            }
            Event::SearchCompleted { query, results, .. } => {
                state.remember_tracks(&results.tracks);
                state.search_query = query;
                state.search_results = Some(*results);
            }
            Event::PlaylistsLoaded { page, .. } => {
                state.playlists = page.items;
            }
            Event::PlaylistLoaded { detail, .. } | Event::PlaylistUpdated { detail, .. } => {
                let tracks: Vec<_> = detail
                    .entries
                    .iter()
                    .filter_map(|e| e.track.clone())
                    .collect();
                state.remember_tracks(&tracks);
                let updated_summary = detail.playlist.clone();
                if let Some(slot) = state
                    .playlists
                    .iter_mut()
                    .find(|p| p.id == updated_summary.id)
                {
                    *slot = updated_summary;
                } else {
                    state.playlists.push(updated_summary);
                }
                state.current_playlist = Some(*detail);
                if is_playlist_update {
                    state.set_banner("Playlist updated", false);
                }
            }
            Event::PlaylistDeleted { id, .. } => {
                state.playlists.retain(|p| p.id != id);
                if state
                    .current_playlist
                    .as_ref()
                    .is_some_and(|d| d.playlist.id == id)
                {
                    state.current_playlist = None;
                    state.route = Route::Playlists;
                }
                state.set_banner("Playlist deleted", false);
            }
            Event::HistoryLoaded { page, .. } => {
                state.history = page.items;
            }
            Event::LyricsLoaded {
                track_id, lyrics, ..
            } => {
                state.track_lyrics.insert(track_id, lyrics);
            }
            Event::StateChanged | Event::CoverReady { .. } => {}
            Event::Notice { message } => {
                state.set_banner(message, false);
            }
            Event::Error { error, .. } => {
                state.set_banner(error.to_string(), true);
            }
        }
    }
}

pub(crate) fn maybe_bootstrap_after_auth(tui: &TuiApp, snap: &AppSnapshot) {
    match &snap.auth {
        AuthState::SignedIn { profile_id, .. } => {
            let needs_bootstrap = {
                let mut state = tui.state.borrow_mut();
                if state.modal == Modal::SignIn {
                    state.modal = Modal::None;
                    state.focus = FocusArea::Main;
                    state.set_banner("Signed in", false);
                }
                if state.bootstrapped_profile.as_ref() == Some(profile_id) {
                    false
                } else {
                    state.bootstrapped_profile = Some(profile_id.clone());
                    true
                }
            };
            if needs_bootstrap {
                let _ = tui.core.dispatch(Command::LoadAlbums {
                    query: ListQuery::default(),
                });
                let _ = tui.core.dispatch(Command::LoadArtists {
                    query: ArtistListQuery::default(),
                });
                let _ = tui.core.dispatch(Command::LoadPlaylists {
                    query: PageQuery::default(),
                });
                let _ = tui.core.dispatch(Command::LoadHistory {
                    query: PageQuery::default(),
                });
                tui.focus_current();
            }
        }
        AuthState::SignedOut => {
            let open_login = {
                let mut state = tui.state.borrow_mut();
                state.bootstrapped_profile = None;
                if state.modal == Modal::None && snap.profiles.is_empty() {
                    state.modal = Modal::SignIn;
                    state.focus = FocusArea::Modal;
                    true
                } else {
                    false
                }
            };
            if open_login {
                tui.focus_current();
            }
        }
        AuthState::SigningIn { .. } => {}
    }
}

pub(crate) fn activate_sidebar(tui: &TuiApp, index: usize) {
    let action = tui.state.borrow().sidebar_actions.get(index).cloned();
    let Some(SidebarAction::Navigate(route)) = action else {
        return;
    };
    if route != Route::Playlists || tui.state.borrow().route != Route::Playlists {
        navigate_to(tui, route);
        return;
    }
    {
        let mut s = tui.state.borrow_mut();
        s.playlists_expanded = !s.playlists_expanded;
    }
    let snap = tui.core.snapshot();
    tui.render_all(&snap);
}

fn load_route(tui: &TuiApp, route: Route) {
    match route {
        Route::Home => {
            let _ = tui.core.dispatch(Command::LoadAlbums {
                query: ListQuery::default(),
            });
            let _ = tui.core.dispatch(Command::LoadPlaylists {
                query: PageQuery::default(),
            });
            let _ = tui.core.dispatch(Command::LoadArtists {
                query: ArtistListQuery::default(),
            });
        }
        Route::Albums => {
            let _ = tui.core.dispatch(Command::LoadAlbums {
                query: ListQuery::default(),
            });
        }
        Route::AlbumDetail(id) => {
            let _ = tui.core.dispatch(Command::LoadAlbum { id });
        }
        Route::Artists => {
            let _ = tui.core.dispatch(Command::LoadArtists {
                query: ArtistListQuery::default(),
            });
        }
        Route::ArtistDetail(id) => {
            let _ = tui.core.dispatch(Command::LoadArtist { id });
        }
        Route::Playlists => {
            let _ = tui.core.dispatch(Command::LoadPlaylists {
                query: PageQuery::default(),
            });
        }
        Route::PlaylistDetail(id) => {
            let _ = tui.core.dispatch(Command::LoadPlaylist { id });
        }
        Route::History => {
            let _ = tui.core.dispatch(Command::LoadHistory {
                query: PageQuery::default(),
            });
        }
        Route::Search | Route::Settings => {}
    }
}

pub(crate) fn navigate_to(tui: &TuiApp, route: Route) {
    tui.state.borrow_mut().navigate(route);
    load_route(tui, route);
    tui.state.borrow_mut().focus = FocusArea::Main;
    tui.focus_current();
    tui.render_all(&tui.core.snapshot());
}

pub(crate) fn activate_main(tui: &TuiApp, index: usize) {
    let action = tui.state.borrow().main_actions.get(index).cloned();
    let Some(action) = action else {
        return;
    };
    match action {
        MainAction::OpenAlbum(id) => navigate_to(tui, Route::AlbumDetail(id)),
        MainAction::OpenArtist(id) => navigate_to(tui, Route::ArtistDetail(id)),
        MainAction::OpenPlaylist(id) => navigate_to(tui, Route::PlaylistDetail(id)),
        MainAction::PlayAlbumTrack {
            album_id,
            start_index,
        } => {
            let _ = tui.core.dispatch(Command::PlayAlbum {
                album_id,
                start_index,
            });
        }
        MainAction::PlayPlaylistTrack {
            playlist_id,
            start_index,
        } => {
            let _ = tui.core.dispatch(Command::PlayPlaylist {
                playlist_id,
                start_index,
            });
        }
        MainAction::PlayTrack(track_id) => {
            let _ = tui.core.dispatch(Command::PlayQueue {
                tracks: vec![track_id],
                start_index: 0,
            });
        }
        MainAction::SetQuality(quality) => {
            let _ = tui.core.dispatch(Command::SetAudioQuality { quality });
        }
        MainAction::SetReplayGain(mode) => {
            let preamp_db = tui.core.snapshot().playback.preamp_db;
            let _ = tui
                .core
                .dispatch(Command::SetReplayGain { mode, preamp_db });
        }
        MainAction::ToggleTheme => {
            let next = tui.state.borrow().theme.toggled();
            tui.apply_theme(next);
            return;
        }
        MainAction::SelectProfile(profile_id) => {
            let _ = tui.core.dispatch(Command::SelectProfile { profile_id });
        }
        MainAction::OpenSignIn => {
            open_modal(tui, Modal::SignIn);
            return;
        }
        MainAction::SignOut => {
            let _ = tui.core.dispatch(Command::SignOut);
        }
        MainAction::FlushHistory => {
            let _ = tui.core.dispatch(Command::FlushHistory);
        }
        MainAction::None => {}
    }
    let snap = tui.core.snapshot();
    tui.render_all(&snap);
}

pub(crate) fn select_detail_tab(tui: &TuiApp, index: usize) {
    let mut load_lyrics_id = None;
    {
        let mut state = tui.state.borrow_mut();
        match state.route {
            Route::AlbumDetail(id) => {
                state.album_tab = match index {
                    1 => {
                        if let Some(track) = state
                            .current_album
                            .as_ref()
                            .filter(|d| d.album.id == id)
                            .and_then(|d| d.tracks.first())
                        {
                            load_lyrics_id = Some(track.id);
                        }
                        AlbumTab::Lyrics
                    }
                    2 => AlbumTab::Credits,
                    _ => AlbumTab::Tracks,
                };
            }
            Route::ArtistDetail(_) => {
                state.artist_tab = match index {
                    1 => ArtistTab::Albums,
                    2 => ArtistTab::About,
                    _ => ArtistTab::Overview,
                };
            }
            _ => {}
        }
    }
    if let Some(track_id) = load_lyrics_id {
        let _ = tui.core.dispatch(Command::LoadLyrics { track_id });
    }
    let snap = tui.core.snapshot();
    tui.render_all(&snap);
}

pub(crate) fn activate_modal_item(tui: &TuiApp, index: usize) {
    let action = tui.state.borrow().modal_actions.get(index).cloned();
    let Some(action) = action else {
        return;
    };
    match action {
        ModalAction::SkipToQueue(idx) => {
            let _ = tui.core.dispatch(Command::SkipTo { index: idx });
        }
        ModalAction::TransferToDevice(device_id) => {
            let _ = tui.core.dispatch(Command::TransferTo { device_id });
            close_modal(tui);
        }
        ModalAction::AddToPlaylist {
            playlist_id,
            revision,
            track_id,
        } => {
            let _ = tui.core.dispatch(Command::AddToPlaylist {
                id: playlist_id,
                revision,
                tracks: vec![track_id],
            });
            close_modal(tui);
        }
        ModalAction::SeekToMs(position_ms) => {
            let _ = tui.core.dispatch(Command::Seek { position_ms });
        }
        ModalAction::None => {}
    }
    let snap = tui.core.snapshot();
    tui.render_all(&snap);
}

pub(crate) fn submit_search(tui: &TuiApp, raw_query: &str) {
    let query = raw_query.trim().to_owned();
    if query.is_empty() {
        return;
    }
    {
        let mut state = tui.state.borrow_mut();
        state.search_query.clone_from(&query);
        state.navigate(Route::Search);
        state.focus = FocusArea::Main;
    }
    let _ = tui.core.dispatch(Command::Search {
        query: SearchQuery {
            q: query,
            limit: Some(25),
            library_id: None,
        },
    });
    tui.focus_current();
    let snap = tui.core.snapshot();
    tui.render_all(&snap);
}

pub(crate) fn submit_sign_in(tui: &TuiApp) {
    let base_url = tui.widgets.signin_url.value().trim().to_owned();
    let username = tui.widgets.signin_user.value().trim().to_owned();
    let password = tui.widgets.signin_pass.value();
    let raw_label = tui.widgets.signin_label.value().trim().to_owned();

    if base_url.is_empty() || username.is_empty() || password.is_empty() {
        tui.state
            .borrow_mut()
            .set_banner("Server URL, username, and password are required", true);
        let snap = tui.core.snapshot();
        tui.render_all(&snap);
        return;
    }
    let label = if raw_label.is_empty() {
        base_url.clone()
    } else {
        raw_label
    };
    let profile_id = match slugify_profile_id(&label, &base_url) {
        Ok(id) => id,
        Err(msg) => {
            tui.state.borrow_mut().set_banner(msg, true);
            let snap = tui.core.snapshot();
            tui.render_all(&snap);
            return;
        }
    };

    tui.widgets.signin_pass.set_value("");
    let _ = tui.core.dispatch(Command::SignIn {
        profile_id,
        label,
        base_url,
        username,
        password: SecretString::new(password),
        device_name: None,
    });
    tui.state.borrow_mut().set_banner("Signing in...", false);
    let snap = tui.core.snapshot();
    tui.render_all(&snap);
}

pub(crate) fn submit_prompt(tui: &TuiApp, raw_value: &str) {
    let name = raw_value.trim().to_owned();
    if name.is_empty() {
        return;
    }
    let modal = tui.state.borrow().modal.clone();
    match modal {
        Modal::CreatePlaylist => {
            let _ = tui.core.dispatch(Command::CreatePlaylist {
                name,
                tracks: Vec::new(),
            });
            close_modal(tui);
        }
        Modal::RenamePlaylist { id, .. } => {
            if let Some(pl) = tui.state.borrow().playlists.iter().find(|p| p.id == id) {
                let _ = tui.core.dispatch(Command::RenamePlaylist {
                    id,
                    revision: pl.revision,
                    name,
                });
            }
            close_modal(tui);
        }
        _ => {}
    }
    let snap = tui.core.snapshot();
    tui.render_all(&snap);
}

pub(crate) fn open_modal(tui: &TuiApp, modal: Modal) {
    match &modal {
        Modal::CreatePlaylist => {
            tui.widgets.prompt_input.set_value("");
        }
        Modal::RenamePlaylist { current_name, .. } => {
            tui.widgets.prompt_input.set_value(current_name);
        }
        Modal::Lyrics => {
            if let Some(ref track) = tui.core.snapshot().now_playing.track {
                let _ = tui
                    .core
                    .dispatch(Command::LoadLyrics { track_id: track.id });
            }
        }
        _ => {}
    }
    {
        let mut state = tui.state.borrow_mut();
        state.modal = modal;
        state.focus = FocusArea::Modal;
        state.last_lyrics_key = None;
    }
    let snap = tui.core.snapshot();
    tui.render_modal(&snap);
    tui.focus_current();
}

pub(crate) fn close_modal(tui: &TuiApp) {
    {
        let mut state = tui.state.borrow_mut();
        state.modal = Modal::None;
        state.focus = FocusArea::Main;
    }
    tui.widgets.modal_overlay.visible(false);
    tui.focus_current();
}

pub(crate) fn toggle_modal(tui: &TuiApp, modal: Modal) {
    if tui.state.borrow().modal == modal {
        close_modal(tui);
    } else {
        open_modal(tui, modal);
    }
}

pub(crate) fn open_add_to_playlist(tui: &TuiApp) {
    let snap = tui.core.snapshot();
    let main_idx = tui.widgets.main_list.selected();
    let Some((track_id, track_title)) = tui.state.borrow().selected_track(main_idx, &snap) else {
        tui.state.borrow_mut().set_banner("No track selected", true);
        tui.render_all(&snap);
        return;
    };
    open_modal(
        tui,
        Modal::AddToPlaylist {
            track_id,
            track_title,
        },
    );
}

pub(crate) fn toggle_shuffle(tui: &TuiApp) {
    let enabled = tui.core.snapshot().connect.session.shuffle.is_none();
    let _ = tui.core.dispatch(Command::SetShuffle { enabled });
}

pub(crate) fn cycle_repeat(tui: &TuiApp) {
    let next = next_repeat_mode(tui.core.snapshot().connect.session.repeat);
    let _ = tui.core.dispatch(Command::SetRepeat { repeat: next });
}

pub(crate) fn handle_key_capture(tui: &TuiApp, cx: &mut Cx<'_>, key: &KeyEvent) {
    if key.matches("ctrl+c") {
        cx.stop_propagation();
        cx.quit();
        return;
    }

    if tui.is_text_input_focused() {
        if key.matches("escape") {
            cx.stop_propagation();
            if tui.state.borrow().modal == Modal::None {
                tui.state.borrow_mut().focus = FocusArea::Main;
                tui.focus_current();
            } else {
                close_modal(tui);
            }
            return;
        }
        if key.matches("tab") && tui.state.borrow().modal == Modal::SignIn {
            cx.stop_propagation();
            cycle_signin_field(tui, false);
            return;
        }
        if key.matches("shift+tab") && tui.state.borrow().modal == Modal::SignIn {
            cx.stop_propagation();
            cycle_signin_field(tui, true);
        }
    }
}

fn cycle_signin_field(tui: &TuiApp, backwards: bool) {
    let fields = [
        &tui.widgets.signin_url,
        &tui.widgets.signin_user,
        &tui.widgets.signin_pass,
        &tui.widgets.signin_label,
    ];
    let current = tui
        .app
        .focused()
        .and_then(|f| fields.iter().position(|input| f.is(*input)))
        .unwrap_or(0);
    let next = if backwards {
        (current + fields.len() - 1) % fields.len()
    } else {
        (current + 1) % fields.len()
    };
    tui.app.focus(fields[next]);
}

pub(crate) fn handle_key(tui: &TuiApp, cx: &mut Cx<'_>, key: &KeyEvent) {
    if tui.is_text_input_focused() {
        return;
    }

    let modal = tui.state.borrow().modal.clone();
    if modal != Modal::None {
        handle_modal_key(tui, &modal, key);
        return;
    }

    if handle_playback_key(tui, key) || handle_playlist_key(tui, key) {
        return;
    }

    if key.matches("q") {
        cx.quit();
    } else if key.matches("/") {
        tui.state.borrow_mut().focus = FocusArea::SearchInput;
        tui.focus_current();
    } else if key.matches("tab") {
        let next = match tui.state.borrow().focus {
            FocusArea::Sidebar => FocusArea::Main,
            _ => FocusArea::Sidebar,
        };
        tui.state.borrow_mut().focus = next;
        tui.focus_current();
    } else if key.matches("shift+tab") || key.matches("}") {
        cycle_detail_tab(tui, false);
    } else if key.matches("{") {
        cycle_detail_tab(tui, true);
    } else if key.matches("h") || key.matches("left") {
        tui.state.borrow_mut().focus = FocusArea::Sidebar;
        tui.focus_current();
    } else if key.matches("l") || key.matches("right") {
        tui.state.borrow_mut().focus = FocusArea::Main;
        tui.focus_current();
    } else if key.matches("backspace") || key.matches("escape") {
        let prev = tui.state.borrow_mut().navigate_back();
        if let Some(prev) = prev {
            load_route(tui, prev);
            let snap = tui.core.snapshot();
            tui.render_all(&snap);
        }
    } else if key.matches("t") {
        let next = tui.state.borrow().theme.toggled();
        tui.apply_theme(next);
    } else if key.matches("?") {
        toggle_modal(tui, Modal::Help);
    } else if key.matches("1") {
        navigate_to(tui, Route::Home);
    } else if key.matches("2") {
        navigate_to(tui, Route::Albums);
    } else if key.matches("3") {
        navigate_to(tui, Route::Artists);
    } else if key.matches("4") {
        navigate_to(tui, Route::Playlists);
    } else if key.matches("5") {
        navigate_to(tui, Route::History);
    } else if key.matches("6") {
        navigate_to(tui, Route::Settings);
    } else if key.matches("shift+l") {
        toggle_modal(tui, Modal::Lyrics);
    } else if key.matches("shift+q") {
        toggle_modal(tui, Modal::Queue);
    } else if key.matches("shift+d") {
        toggle_modal(tui, Modal::Devices);
    }
}

fn cycle_detail_tab(tui: &TuiApp, backwards: bool) {
    let current = {
        let state = tui.state.borrow();
        match state.route {
            Route::AlbumDetail(_) => match state.album_tab {
                AlbumTab::Tracks => Some(0usize),
                AlbumTab::Lyrics => Some(1),
                AlbumTab::Credits => Some(2),
            },
            Route::ArtistDetail(_) => match state.artist_tab {
                ArtistTab::Overview => Some(0),
                ArtistTab::Albums => Some(1),
                ArtistTab::About => Some(2),
            },
            _ => None,
        }
    };
    let Some(idx) = current else {
        return;
    };
    let next = if backwards {
        (idx + 2) % 3
    } else {
        (idx + 1) % 3
    };
    select_detail_tab(tui, next);
}

fn handle_modal_key(tui: &TuiApp, modal: &Modal, key: &KeyEvent) {
    if key.matches("escape")
        || (matches!(modal, Modal::Lyrics) && key.matches("shift+l"))
        || (matches!(modal, Modal::Queue) && key.matches("shift+q"))
        || (matches!(modal, Modal::Devices) && key.matches("shift+d"))
        || (matches!(modal, Modal::Help) && key.matches("?"))
    {
        close_modal(tui);
        return;
    }
    if matches!(modal, Modal::Queue) && key.matches("d") {
        let idx = tui.widgets.modal_list.selected();
        let _ = tui.core.dispatch(Command::RemoveFromQueue { index: idx });
    }
}

fn handle_playback_key(tui: &TuiApp, key: &KeyEvent) -> bool {
    if key.matches("space") {
        let _ = tui.core.dispatch(Command::TogglePlayPause);
    } else if key.matches("]") || key.matches(">") {
        let _ = tui.core.dispatch(Command::Next);
    } else if key.matches("[") || key.matches("<") {
        let _ = tui.core.dispatch(Command::Previous);
    } else if key.matches(".") {
        let pos = tui
            .core
            .snapshot()
            .playback_position_ms(now_unix_ms())
            .unwrap_or(0);
        let _ = tui.core.dispatch(Command::Seek {
            position_ms: pos.saturating_add(10_000),
        });
    } else if key.matches(",") {
        let pos = tui
            .core
            .snapshot()
            .playback_position_ms(now_unix_ms())
            .unwrap_or(0);
        let _ = tui.core.dispatch(Command::Seek {
            position_ms: pos.saturating_sub(10_000),
        });
    } else if key.matches("-") {
        let vol = tui.core.snapshot().connect.session.volume.saturating_sub(5);
        let _ = tui.core.dispatch(Command::SetVolume { volume: vol });
    } else if key.matches("=") || key.matches("+") {
        let vol = tui
            .core
            .snapshot()
            .connect
            .session
            .volume
            .saturating_add(5)
            .min(100);
        let _ = tui.core.dispatch(Command::SetVolume { volume: vol });
    } else if key.matches("z") {
        toggle_shuffle(tui);
    } else if key.matches("x") {
        cycle_repeat(tui);
    } else {
        return false;
    }
    true
}

fn handle_playlist_key(tui: &TuiApp, key: &KeyEvent) -> bool {
    let route = tui.state.borrow().route;
    if key.matches("a") {
        open_add_to_playlist(tui);
        return true;
    }
    if key.matches("n") {
        open_modal(tui, Modal::CreatePlaylist);
        return true;
    }
    if key.matches("r") {
        let target = match route {
            Route::PlaylistDetail(id) => tui
                .state
                .borrow()
                .current_playlist
                .as_ref()
                .filter(|d| d.playlist.id == id)
                .map(|d| (d.playlist.id, d.playlist.name.clone())),
            Route::Playlists => {
                let idx = tui.widgets.main_list.selected();
                tui.state
                    .borrow()
                    .playlists
                    .get(idx)
                    .map(|p| (p.id, p.name.clone()))
            }
            _ => None,
        };
        if let Some((id, current_name)) = target {
            open_modal(tui, Modal::RenamePlaylist { id, current_name });
            return true;
        }
    }
    if key.matches("d") {
        match route {
            Route::Playlists => {
                let idx = tui.widgets.main_list.selected();
                if let Some(pl) = tui.state.borrow().playlists.get(idx).cloned() {
                    let _ = tui.core.dispatch(Command::DeletePlaylist { id: pl.id });
                    return true;
                }
            }
            Route::PlaylistDetail(id) => {
                let idx = tui.widgets.main_list.selected();
                if let Some(detail) = tui
                    .state
                    .borrow()
                    .current_playlist
                    .as_ref()
                    .filter(|d| d.playlist.id == id)
                    .cloned()
                    && let Some(entry) = detail.entries.get(idx)
                {
                    let _ = tui.core.dispatch(Command::RemoveFromPlaylist {
                        id,
                        revision: detail.playlist.revision,
                        position: entry.position,
                    });
                    return true;
                }
            }
            _ => {}
        }
    }
    if (key.matches("shift+k") || key.matches("shift+j"))
        && let Route::PlaylistDetail(id) = route
    {
        let idx = tui.widgets.main_list.selected();
        if let Some(detail) = tui
            .state
            .borrow()
            .current_playlist
            .as_ref()
            .filter(|d| d.playlist.id == id)
            .cloned()
        {
            let target = if key.matches("shift+k") {
                idx.checked_sub(1)
            } else if idx + 1 < detail.entries.len() {
                Some(idx + 1)
            } else {
                None
            };
            if let Some(to) = target {
                let _ = tui.core.dispatch(Command::MoveInPlaylist {
                    id,
                    revision: detail.playlist.revision,
                    from: idx,
                    to,
                });
                tui.widgets.main_list.select(to);
                return true;
            }
        }
    }
    false
}
