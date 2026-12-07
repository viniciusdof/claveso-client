use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use claveso_core::protocol::{LyricsText, Playback, Repeat};
use claveso_core::{AppSnapshot, AudioQuality, AuthState, CoreHandle, EventSubscription};
use opentui::prelude::*;

use crate::actions;
use crate::state::{
    AlbumTab, ArtistTab, FocusArea, Modal, Route, UiState, active_lyric_index,
    connect_status_badge, format_artists, format_duration_ms, format_track_credits, now_unix_ms,
};
use crate::theme::{Palette, ThemeVariant};

pub(crate) struct TuiApp {
    pub(crate) app: App,
    pub(crate) core: CoreHandle,
    pub(crate) events: EventSubscription,
    pub(crate) state: RefCell<UiState>,
    pub(crate) widgets: Widgets,
}

pub(crate) struct Widgets {
    pub(crate) root_shell: View,
    pub(crate) top_bar: View,
    pub(crate) top_brand: Text,
    pub(crate) search_input: Input,
    pub(crate) top_status: Text,

    pub(crate) sidebar_box: View,
    pub(crate) sidebar_list: Select,

    pub(crate) main_box: View,
    pub(crate) main_header: Text,
    pub(crate) main_tabs: TabSelect,
    pub(crate) main_list: Select,
    pub(crate) main_detail: Text,
    pub(crate) status_line: Text,

    pub(crate) player_bar: View,
    pub(crate) btn_prev: Text,
    pub(crate) btn_play: Text,
    pub(crate) btn_next: Text,
    pub(crate) btn_shuffle: Text,
    pub(crate) btn_repeat: Text,
    pub(crate) vol_text: Text,
    pub(crate) now_playing_text: Text,
    pub(crate) btn_add_pl: Text,
    pub(crate) btn_lyrics: Text,
    pub(crate) btn_queue: Text,
    pub(crate) btn_devices: Text,
    pub(crate) time_elapsed: Text,
    pub(crate) progress_slider: Slider,
    pub(crate) time_total: Text,

    pub(crate) modal_overlay: View,
    pub(crate) modal_box: View,
    pub(crate) modal_hint: Text,
    pub(crate) modal_list: Select,
    pub(crate) signin_form: View,
    pub(crate) signin_url: Input,
    pub(crate) signin_user: Input,
    pub(crate) signin_pass: Input,
    pub(crate) signin_label: Input,
    pub(crate) prompt_form: View,
    pub(crate) prompt_label: Text,
    pub(crate) prompt_input: Input,
}

pub(crate) fn mount_ui(
    app: &App,
    core: CoreHandle,
    remote_mode: bool,
    initial_theme: ThemeVariant,
) -> Rc<TuiApp> {
    let palette = initial_theme.palette();
    app.set_theme(palette.to_opentui_theme());

    let widgets = build_widgets(app, palette);
    app.root().bg(palette.bg).add(&widgets.root_shell);
    app.root().add(&widgets.modal_overlay);

    let events = core.subscribe();
    let tui = Rc::new(TuiApp {
        app: app.clone(),
        core,
        events,
        state: RefCell::new(UiState::new(remote_mode, initial_theme)),
        widgets,
    });

    wire_interactions(&tui);
    tui.sync_from_core();
    tui.focus_current();

    let tick_tui = Rc::clone(&tui);
    let _ = app.set_interval(Duration::from_millis(250), move |_cx| {
        tick_tui.tick_playback();
    });

    tui
}

fn build_top_bar(app: &App, p: Palette) -> (View, Text, Input, Text) {
    let top_brand = Text::new(app, "CLAVESO").fg(p.accent).bold();
    let search_input = Input::new(app)
        .placeholder("/ Search artists, albums, tracks...")
        .colors(p.fg, p.well)
        .focused_colors(p.fg, p.well)
        .placeholder_color(p.faint)
        .width(36)
        .height(1);
    let top_status = Text::new(app, "○ Disconnected").fg(p.soft);

    let top_left = View::new(app)
        .row()
        .gap(2)
        .align_items(Align::Center)
        .child(&top_brand)
        .child(&search_input);
    let top_bar = View::new(app)
        .row()
        .justify(Justify::SpaceBetween)
        .align_items(Align::Center)
        .height(3)
        .padding_x(1)
        .bg(p.panel)
        .border(BorderStyle::Rounded)
        .border_color(p.line)
        .child(&top_left)
        .child(&top_status);
    (top_bar, top_brand, search_input, top_status)
}

fn build_sidebar(app: &App, p: Palette) -> (View, Select) {
    let sidebar_list = Select::new(app)
        .show_description(false)
        .show_indicator(true)
        .colors(p.soft, p.panel)
        .focused_colors(p.fg, p.panel)
        .selected_colors(p.accent, p.highlight_bg)
        .grow(1.0);
    let sidebar_box = View::new(app)
        .width(24)
        .bg(p.panel)
        .border(BorderStyle::Rounded)
        .border_color(p.line)
        .focus_border_color(p.accent)
        .title(" My Library ")
        .padding_x(1)
        .child(&sidebar_list);
    (sidebar_box, sidebar_list)
}

fn build_widgets(app: &App, p: Palette) -> Widgets {
    let (top_bar, top_brand, search_input, top_status) = build_top_bar(app, p);
    let (sidebar_box, sidebar_list) = build_sidebar(app, p);

    let main_header = Text::new(app, "Home").fg(p.soft).truncate(true);
    let main_tabs = TabSelect::new(app)
        .show_description(false)
        .visible(false)
        .height(2);
    let main_list = Select::new(app)
        .show_description(true)
        .show_indicator(true)
        .show_scroll_indicator(true)
        .colors(p.fg, p.panel)
        .focused_colors(p.fg, p.panel)
        .selected_colors(p.accent, p.highlight_bg)
        .description_colors(p.faint, p.soft)
        .grow(1.0);
    let main_detail = Text::new(app, "").fg(p.fg).visible(false).grow(1.0);
    let status_line = Text::new(app, "").fg(p.faint).height(1).truncate(true);

    let main_box = View::new(app)
        .grow(1.0)
        .bg(p.panel)
        .border(BorderStyle::Rounded)
        .border_color(p.line)
        .focus_border_color(p.accent)
        .title(" Home ")
        .padding_x(1)
        .gap(1)
        .child(&main_header)
        .child(&main_tabs)
        .child(&main_list)
        .child(&main_detail)
        .child(&status_line);

    let body_row = View::new(app)
        .row()
        .grow(1.0)
        .gap(1)
        .child(&sidebar_box)
        .child(&main_box);

    let player = build_player_bar(app, p);
    let modal = build_modal_widgets(app, p);

    let root_shell = View::new(app)
        .grow(1.0)
        .bg(p.bg)
        .padding_x(1)
        .child(&top_bar)
        .child(&body_row)
        .child(&player.bar);

    Widgets {
        root_shell,
        top_bar,
        top_brand,
        search_input,
        top_status,
        sidebar_box,
        sidebar_list,
        main_box,
        main_header,
        main_tabs,
        main_list,
        main_detail,
        status_line,
        player_bar: player.bar,
        btn_prev: player.btn_prev,
        btn_play: player.btn_play,
        btn_next: player.btn_next,
        btn_shuffle: player.btn_shuffle,
        btn_repeat: player.btn_repeat,
        vol_text: player.vol_text,
        now_playing_text: player.now_playing_text,
        btn_add_pl: player.btn_add_pl,
        btn_lyrics: player.btn_lyrics,
        btn_queue: player.btn_queue,
        btn_devices: player.btn_devices,
        time_elapsed: player.time_elapsed,
        progress_slider: player.progress_slider,
        time_total: player.time_total,
        modal_overlay: modal.overlay,
        modal_box: modal.box_view,
        modal_hint: modal.hint,
        modal_list: modal.list,
        signin_form: modal.signin_form,
        signin_url: modal.signin_url,
        signin_user: modal.signin_user,
        signin_pass: modal.signin_pass,
        signin_label: modal.signin_label,
        prompt_form: modal.prompt_form,
        prompt_label: modal.prompt_label,
        prompt_input: modal.prompt_input,
    }
}

struct PlayerBarWidgets {
    bar: View,
    btn_prev: Text,
    btn_play: Text,
    btn_next: Text,
    btn_shuffle: Text,
    btn_repeat: Text,
    vol_text: Text,
    now_playing_text: Text,
    btn_add_pl: Text,
    btn_lyrics: Text,
    btn_queue: Text,
    btn_devices: Text,
    time_elapsed: Text,
    progress_slider: Slider,
    time_total: Text,
}

fn build_player_bar(app: &App, p: Palette) -> PlayerBarWidgets {
    let btn_prev = Text::new(app, "[Prev]").fg(p.soft);
    let btn_play = Text::new(app, "[Play]").fg(p.accent).bold();
    let btn_next = Text::new(app, "[Next]").fg(p.soft);
    let btn_shuffle = Text::new(app, "[Shuffle]").fg(p.faint);
    let btn_repeat = Text::new(app, "[Repeat]").fg(p.faint);
    let vol_text = Text::new(app, "Vol 100%").fg(p.soft);
    let now_playing_text = Text::new(app, "Nothing playing")
        .fg(p.fg)
        .truncate(true)
        .grow(1.0);
    let btn_add_pl = Text::new(app, "[+]").fg(p.soft);
    let btn_lyrics = Text::new(app, "[L Lyrics]").fg(p.soft);
    let btn_queue = Text::new(app, "[Q Queue]").fg(p.soft);
    let btn_devices = Text::new(app, "[D Devices]").fg(p.soft);

    let transport_row = View::new(app)
        .row()
        .gap(1)
        .align_items(Align::Center)
        .height(1)
        .child(&btn_prev)
        .child(&btn_play)
        .child(&btn_next)
        .child(&btn_shuffle)
        .child(&btn_repeat)
        .child(&vol_text)
        .child(&View::new(app).grow(1.0))
        .child(&btn_add_pl)
        .child(&btn_lyrics)
        .child(&btn_queue)
        .child(&btn_devices);

    let time_elapsed = Text::new(app, "00:00").fg(p.soft).width(6);
    let progress_slider = Slider::new(app)
        .horizontal()
        .range(0.0, 1.0)
        .colors(p.accent, p.line)
        .height(1)
        .grow(1.0)
        .max_width(48);
    let time_total = Text::new(app, "00:00").fg(p.faint).width(6);

    let progress_row = View::new(app)
        .row()
        .gap(1)
        .align_items(Align::Center)
        .height(1)
        .child(&time_elapsed)
        .child(&progress_slider)
        .child(&time_total)
        .child(&now_playing_text);

    let bar = View::new(app)
        .height(4)
        .bg(p.well)
        .border(BorderStyle::Rounded)
        .border_color(p.line)
        .padding_x(1)
        .child(&transport_row)
        .child(&progress_row);

    PlayerBarWidgets {
        bar,
        btn_prev,
        btn_play,
        btn_next,
        btn_shuffle,
        btn_repeat,
        vol_text,
        now_playing_text,
        btn_add_pl,
        btn_lyrics,
        btn_queue,
        btn_devices,
        time_elapsed,
        progress_slider,
        time_total,
    }
}

struct ModalWidgets {
    overlay: View,
    box_view: View,
    hint: Text,
    list: Select,
    signin_form: View,
    signin_url: Input,
    signin_user: Input,
    signin_pass: Input,
    signin_label: Input,
    prompt_form: View,
    prompt_label: Text,
    prompt_input: Input,
}

fn build_modal_widgets(app: &App, p: Palette) -> ModalWidgets {
    let hint = Text::new(app, "").fg(p.soft).height(1).truncate(true);
    let list = Select::new(app)
        .show_description(true)
        .show_indicator(true)
        .show_scroll_indicator(true)
        .colors(p.fg, p.well)
        .focused_colors(p.fg, p.well)
        .selected_colors(p.accent, p.highlight_bg)
        .description_colors(p.faint, p.soft)
        .grow(1.0);

    let make_input = |placeholder: &str| {
        Input::new(app)
            .placeholder(placeholder)
            .colors(p.fg, p.panel)
            .focused_colors(p.fg, p.panel)
            .placeholder_color(p.faint)
            .height(1)
    };
    let signin_url = make_input("http://127.0.0.1:3000");
    let signin_user = make_input("username");
    let signin_pass = make_input("password");
    let signin_label = make_input("Home Server (optional)");

    let signin_form = View::new(app)
        .gap(1)
        .visible(false)
        .child(&Text::new(app, "Server URL").fg(p.soft))
        .child(&signin_url)
        .child(&Text::new(app, "Username").fg(p.soft))
        .child(&signin_user)
        .child(&Text::new(app, "Password").fg(p.soft))
        .child(&signin_pass)
        .child(&Text::new(app, "Profile Label").fg(p.soft))
        .child(&signin_label);

    let prompt_label = Text::new(app, "Name").fg(p.soft).height(1);
    let prompt_input = make_input("Enter name...");
    let prompt_form = View::new(app)
        .gap(1)
        .visible(false)
        .child(&prompt_label)
        .child(&prompt_input);

    let box_view = View::new(app)
        .width(68)
        .height(20)
        .bg(p.well)
        .border(BorderStyle::Rounded)
        .border_color(p.accent)
        .title(" Modal ")
        .padding(1)
        .gap(1)
        .child(&hint)
        .child(&list)
        .child(&signin_form)
        .child(&prompt_form);

    let overlay = View::new(app)
        .absolute()
        .position(Edge::Top, 0)
        .position(Edge::Left, 0)
        .size(Length::percent(100.0), Length::percent(100.0))
        .justify(Justify::Center)
        .align_items(Align::Center)
        .z_index(100)
        .visible(false)
        .child(&box_view);

    ModalWidgets {
        overlay,
        box_view,
        hint,
        list,
        signin_form,
        signin_url,
        signin_user,
        signin_pass,
        signin_label,
        prompt_form,
        prompt_label,
        prompt_input,
    }
}

fn wire_interactions(tui: &Rc<TuiApp>) {
    let t = Rc::clone(tui);
    tui.widgets.sidebar_list.on_select(move |_cx, idx, _opt| {
        actions::activate_sidebar(&t, idx);
    });

    let t = Rc::clone(tui);
    tui.widgets.main_list.on_select(move |_cx, idx, _opt| {
        actions::activate_main(&t, idx);
    });

    let t = Rc::clone(tui);
    tui.widgets.main_tabs.on_change(move |_cx, idx, _opt| {
        actions::select_detail_tab(&t, idx);
    });

    let t = Rc::clone(tui);
    tui.widgets.modal_list.on_select(move |_cx, idx, _opt| {
        actions::activate_modal_item(&t, idx);
    });

    let t = Rc::clone(tui);
    tui.widgets.search_input.on_submit(move |_cx, query| {
        actions::submit_search(&t, query);
    });

    let t = Rc::clone(tui);
    tui.widgets.signin_url.on_submit(move |_cx, _| {
        t.app.focus(&t.widgets.signin_user);
    });
    let t = Rc::clone(tui);
    tui.widgets.signin_user.on_submit(move |_cx, _| {
        t.app.focus(&t.widgets.signin_pass);
    });
    let t = Rc::clone(tui);
    tui.widgets.signin_pass.on_submit(move |_cx, _| {
        actions::submit_sign_in(&t);
    });
    let t = Rc::clone(tui);
    tui.widgets.signin_label.on_submit(move |_cx, _| {
        actions::submit_sign_in(&t);
    });

    let t = Rc::clone(tui);
    tui.widgets.prompt_input.on_submit(move |_cx, value| {
        actions::submit_prompt(&t, value);
    });

    let t = Rc::clone(tui);
    tui.widgets.progress_slider.on_change(move |_cx, ms| {
        if ms.is_finite() && ms >= 0.0 {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "slider value is clamped to non-negative track milliseconds"
            )]
            let target_ms = ms as u64;
            let _ = t.core.dispatch(claveso_core::Command::Seek {
                position_ms: target_ms,
            });
        }
    });

    wire_mouse_clicks(tui);

    let t = Rc::clone(tui);
    tui.app.on_key_capture(move |cx, key| {
        actions::handle_key_capture(&t, cx, key);
    });

    let t = Rc::clone(tui);
    tui.app.on_key(move |cx, key| {
        actions::handle_key(&t, cx, key);
    });
}

fn bind_click(widget: &Text, f: impl Fn() + 'static) {
    widget.on_mouse(move |_cx, ev| {
        if matches!(ev.kind, MouseEventKind::Down(MouseButton::Left)) {
            f();
        }
    });
}

fn wire_mouse_clicks(tui: &Rc<TuiApp>) {
    let t = Rc::clone(tui);
    bind_click(&tui.widgets.btn_prev, move || {
        let _ = t.core.dispatch(claveso_core::Command::Previous);
    });
    let t = Rc::clone(tui);
    bind_click(&tui.widgets.btn_play, move || {
        let _ = t.core.dispatch(claveso_core::Command::TogglePlayPause);
    });
    let t = Rc::clone(tui);
    bind_click(&tui.widgets.btn_next, move || {
        let _ = t.core.dispatch(claveso_core::Command::Next);
    });
    let t = Rc::clone(tui);
    bind_click(&tui.widgets.btn_shuffle, move || {
        actions::toggle_shuffle(&t);
    });
    let t = Rc::clone(tui);
    bind_click(&tui.widgets.btn_repeat, move || {
        actions::cycle_repeat(&t);
    });
    let t = Rc::clone(tui);
    bind_click(&tui.widgets.btn_add_pl, move || {
        actions::open_add_to_playlist(&t);
    });
    let t = Rc::clone(tui);
    bind_click(&tui.widgets.btn_lyrics, move || {
        actions::toggle_modal(&t, Modal::Lyrics);
    });
    let t = Rc::clone(tui);
    bind_click(&tui.widgets.btn_queue, move || {
        actions::toggle_modal(&t, Modal::Queue);
    });
    let t = Rc::clone(tui);
    bind_click(&tui.widgets.btn_devices, move || {
        actions::toggle_modal(&t, Modal::Devices);
    });
}

impl TuiApp {
    pub(crate) fn sync_from_core(&self) {
        actions::drain_core_events(self);
        let snap = self.core.snapshot();
        actions::maybe_bootstrap_after_auth(self, &snap);
        self.render_all(&snap);
    }

    pub(crate) fn tick_playback(&self) {
        let snap = self.core.snapshot();
        self.render_player_bar(&snap);
        if self.state.borrow_mut().clear_expired_banner() {
            self.render_status_line(&snap);
        }
        let should_refresh_lyrics = {
            let state = self.state.borrow();
            state.modal == Modal::Lyrics && state.last_lyrics_key != Some(current_lyrics_key(&snap))
        };
        if should_refresh_lyrics {
            self.render_modal(&snap);
        }
    }

    pub(crate) fn apply_theme(&self, variant: ThemeVariant) {
        let p = variant.palette();
        self.state.borrow_mut().theme = variant;
        self.app.set_theme(p.to_opentui_theme());
        self.app.root().bg(p.bg);
        self.widgets.root_shell.bg(p.bg);
        self.widgets.top_bar.bg(p.panel).border_color(p.line);
        self.widgets.top_brand.fg(p.accent);
        self.widgets
            .search_input
            .colors(p.fg, p.well)
            .focused_colors(p.fg, p.well)
            .placeholder_color(p.faint);
        self.widgets
            .sidebar_box
            .bg(p.panel)
            .border_color(p.line)
            .focus_border_color(p.accent);
        self.widgets
            .sidebar_list
            .colors(p.soft, p.panel)
            .focused_colors(p.fg, p.panel)
            .selected_colors(p.accent, p.highlight_bg);
        self.widgets
            .main_box
            .bg(p.panel)
            .border_color(p.line)
            .focus_border_color(p.accent);
        self.widgets
            .main_list
            .colors(p.fg, p.panel)
            .focused_colors(p.fg, p.panel)
            .selected_colors(p.accent, p.highlight_bg)
            .description_colors(p.faint, p.soft);
        self.widgets.main_detail.fg(p.fg);
        self.widgets.player_bar.bg(p.well).border_color(p.line);
        self.widgets.progress_slider.colors(p.accent, p.line);
        self.widgets.modal_box.bg(p.well).border_color(p.accent);
        self.widgets
            .modal_list
            .colors(p.fg, p.well)
            .focused_colors(p.fg, p.well)
            .selected_colors(p.accent, p.highlight_bg)
            .description_colors(p.faint, p.soft);
        let snap = self.core.snapshot();
        self.render_all(&snap);
    }

    pub(crate) fn render_all(&self, snap: &AppSnapshot) {
        self.render_top_bar(snap);
        self.render_sidebar();
        self.render_main(snap);
        self.render_player_bar(snap);
        self.render_modal(snap);
    }

    fn render_top_bar(&self, snap: &AppSnapshot) {
        let state = self.state.borrow();
        let p = state.theme.palette();
        let profile_part = match &snap.auth {
            AuthState::SignedIn { user, .. } => format!("{}  ", user.username),
            AuthState::SigningIn { .. } => "Signing in...  ".to_owned(),
            AuthState::SignedOut => "Signed out  ".to_owned(),
        };
        let remote_badge = if state.remote_mode { "REMOTE  " } else { "" };
        let status_label = connect_status_badge(snap.connect.status);
        let status_color = match snap.connect.status {
            claveso_core::ConnectStatus::Connected => p.ok,
            claveso_core::ConnectStatus::Connecting | claveso_core::ConnectStatus::Reconnecting => {
                p.accent
            }
            claveso_core::ConnectStatus::Disconnected | claveso_core::ConnectStatus::Closed => {
                p.faint
            }
        };
        self.widgets.top_status.set_text(vec![
            remote_badge.fg(p.warn).bold(),
            profile_part.fg(p.soft),
            status_label.fg(status_color),
            "  [?] Help".fg(p.faint),
        ]);
    }

    fn render_sidebar(&self) {
        let options = self.state.borrow_mut().build_sidebar();
        self.widgets.sidebar_list.options(options);
    }

    fn render_main(&self, snap: &AppSnapshot) {
        let (title, subtitle, options, route, album_tab, artist_tab, detail_text, p) = {
            let mut state = self.state.borrow_mut();
            let _ = state.clear_expired_banner();
            let (title, subtitle, options) = state.build_main(snap);
            let detail_text = build_detail_panel_text(&state, snap);
            (
                title,
                subtitle,
                options,
                state.route,
                state.album_tab,
                state.artist_tab,
                detail_text,
                state.theme.palette(),
            )
        };

        self.widgets.main_box.title(format!(" {title} "));
        self.widgets.main_header.set_text(subtitle).fg(p.soft);

        match route {
            Route::AlbumDetail(_) => {
                self.widgets
                    .main_tabs
                    .options(["Tracks", "Lyrics", "Credits"])
                    .select(match album_tab {
                        AlbumTab::Tracks => 0,
                        AlbumTab::Lyrics => 1,
                        AlbumTab::Credits => 2,
                    })
                    .visible(true);
            }
            Route::ArtistDetail(_) => {
                self.widgets
                    .main_tabs
                    .options(["Overview", "Albums", "About"])
                    .select(match artist_tab {
                        ArtistTab::Overview => 0,
                        ArtistTab::Albums => 1,
                        ArtistTab::About => 2,
                    })
                    .visible(true);
            }
            _ => {
                self.widgets.main_tabs.visible(false);
            }
        }

        if let Some(text) = detail_text {
            self.widgets.main_list.visible(false);
            self.widgets.main_detail.set_text(text).visible(true);
        } else {
            self.widgets.main_detail.visible(false);
            let has_desc = options.iter().any(|o| !o.description.is_empty());
            self.widgets
                .main_list
                .show_description(has_desc)
                .options(options)
                .visible(true);
        }

        self.render_status_line(snap);
    }

    fn render_status_line(&self, snap: &AppSnapshot) {
        let (banner, p) = {
            let state = self.state.borrow();
            (state.status_banner.clone(), state.theme.palette())
        };
        if let Some(b) = banner.as_ref().filter(|b| b.is_error) {
            self.widgets
                .status_line
                .set_text(b.message.clone())
                .fg(p.warn);
        } else if let Some(err) = &snap.playback.last_error {
            self.widgets
                .status_line
                .set_text(format!("Playback error: {err}"))
                .fg(p.warn);
        } else if let Some(b) = banner {
            self.widgets.status_line.set_text(b.message).fg(p.ok);
        } else {
            self.widgets
                .status_line
                .set_text("[h/l] Panes  [/] Search  [Space] Play/Pause  [L] Lyrics  [Q] Queue  [D] Devices  [t] Theme")
                .fg(p.faint);
        }
    }

    pub(crate) fn render_player_bar(&self, snap: &AppSnapshot) {
        let p = self.state.borrow().theme.palette();
        let is_playing = matches!(
            snap.connect.session.playback,
            Playback::Playing { .. } | Playback::Buffering { .. }
        );
        self.widgets
            .btn_play
            .set_text(if is_playing { "[Pause]" } else { "[Play]" })
            .fg(p.accent);

        let shuffle_on = snap.connect.session.shuffle.is_some();
        self.widgets
            .btn_shuffle
            .fg(if shuffle_on { p.accent } else { p.faint });

        let (repeat_lbl, repeat_col) = match snap.connect.session.repeat {
            Repeat::Off => ("[Repeat]", p.faint),
            Repeat::All => ("[Repeat All]", p.accent),
            Repeat::One => ("[Repeat One]", p.accent),
        };
        self.widgets.btn_repeat.set_text(repeat_lbl).fg(repeat_col);

        self.widgets
            .vol_text
            .set_text(format!("Vol {:>3}%", snap.connect.session.volume))
            .fg(p.soft);

        let quality_tag = match &snap.playback.audio_quality {
            AudioQuality::Original => "ORIG",
            AudioQuality::Transcode { profile } => profile.as_str(),
        };
        let buf_tag = if snap.playback.buffering {
            " · Buffering"
        } else {
            ""
        };
        if let Some(track) = &snap.now_playing.track {
            let album = track.album.as_ref().map_or("Single", |a| a.title.as_str());
            self.widgets.now_playing_text.set_text(vec![
                track.title.clone().fg(p.fg).bold(),
                "  ·  ".fg(p.faint),
                format_artists(&track.artists).fg(p.soft),
                format!("  ·  {album}  [{quality_tag}{buf_tag}]").fg(p.faint),
            ]);
            let dur_ms = track.duration_ms.max(1).cast_unsigned();
            let pos_ms = snap
                .playback_position_ms(now_unix_ms())
                .unwrap_or(0)
                .min(dur_ms);
            self.widgets
                .time_elapsed
                .set_text(format_duration_ms(pos_ms));
            self.widgets.time_total.set_text(format_duration_ms(dur_ms));
            self.widgets
                .progress_slider
                .range(0.0, f64::from(u32::try_from(dur_ms).unwrap_or(u32::MAX)))
                .set_value(f64::from(u32::try_from(pos_ms).unwrap_or(u32::MAX)));
        } else {
            self.widgets
                .now_playing_text
                .set_text(format!("Nothing playing  [{quality_tag}]"))
                .fg(p.faint);
            self.widgets.time_elapsed.set_text("00:00");
            self.widgets.time_total.set_text("00:00");
            self.widgets.progress_slider.range(0.0, 1.0).set_value(0.0);
        }
    }

    pub(crate) fn render_modal(&self, snap: &AppSnapshot) {
        let modal = self.state.borrow().modal.clone();
        if modal == Modal::None {
            self.widgets.modal_overlay.visible(false);
            return;
        }
        self.widgets.modal_overlay.visible(true);

        match modal {
            Modal::SignIn => {
                self.widgets
                    .modal_box
                    .title(" Sign In to Claveso ")
                    .height(18);
                self.widgets
                    .modal_hint
                    .set_text("[Tab] Next field  [Enter] Sign in  [Esc] Close");
                self.widgets.modal_list.visible(false);
                self.widgets.prompt_form.visible(false);
                self.widgets.signin_form.visible(true);
            }
            Modal::CreatePlaylist => {
                self.widgets.modal_box.title(" New Playlist ").height(10);
                self.widgets
                    .modal_hint
                    .set_text("[Enter] Create  [Esc] Cancel");
                self.widgets.prompt_label.set_text("Playlist Name");
                self.widgets.modal_list.visible(false);
                self.widgets.signin_form.visible(false);
                self.widgets.prompt_form.visible(true);
            }
            Modal::RenamePlaylist { .. } => {
                self.widgets.modal_box.title(" Rename Playlist ").height(10);
                self.widgets
                    .modal_hint
                    .set_text("[Enter] Save  [Esc] Cancel");
                self.widgets.prompt_label.set_text("New Playlist Name");
                self.widgets.modal_list.visible(false);
                self.widgets.signin_form.visible(false);
                self.widgets.prompt_form.visible(true);
            }
            _ => {
                let is_lyrics = modal == Modal::Lyrics;
                let (title, hint, options, highlight, should_select) = {
                    let mut state = self.state.borrow_mut();
                    let (title, hint, options, highlight) = state.build_modal(snap);
                    let should_select = if is_lyrics {
                        let key = (snap.now_playing.track.as_ref().map(|t| t.id), highlight);
                        let changed = state.last_lyrics_key != Some(key);
                        state.last_lyrics_key = Some(key);
                        changed
                    } else {
                        true
                    };
                    (title, hint, options, highlight, should_select)
                };
                self.widgets.modal_box.title(title).height(20);
                self.widgets.modal_hint.set_text(hint);
                self.widgets.signin_form.visible(false);
                self.widgets.prompt_form.visible(false);
                self.widgets.modal_list.options(options).visible(true);
                if should_select && let Some(idx) = highlight {
                    self.widgets.modal_list.select(idx);
                }
            }
        }
    }

    pub(crate) fn focus_current(&self) {
        let (focus, modal) = {
            let s = self.state.borrow();
            (s.focus, s.modal.clone())
        };
        match focus {
            FocusArea::Sidebar => self.app.focus(&self.widgets.sidebar_list),
            FocusArea::Main => self.app.focus(&self.widgets.main_list),
            FocusArea::SearchInput => self.app.focus(&self.widgets.search_input),
            FocusArea::Modal => match modal {
                Modal::SignIn => self.app.focus(&self.widgets.signin_url),
                Modal::CreatePlaylist | Modal::RenamePlaylist { .. } => {
                    self.app.focus(&self.widgets.prompt_input);
                }
                _ => self.app.focus(&self.widgets.modal_list),
            },
        }
    }

    pub(crate) fn is_text_input_focused(&self) -> bool {
        self.app.focused().is_some_and(|w| {
            w.is(&self.widgets.search_input)
                || w.is(&self.widgets.signin_url)
                || w.is(&self.widgets.signin_user)
                || w.is(&self.widgets.signin_pass)
                || w.is(&self.widgets.signin_label)
                || w.is(&self.widgets.prompt_input)
        })
    }
}

fn current_lyrics_key(snap: &AppSnapshot) -> (Option<claveso_core::protocol::Id>, Option<usize>) {
    let track_id = snap.now_playing.track.as_ref().map(|t| t.id);
    let active_row = snap
        .now_playing
        .lyrics
        .as_ref()
        .and_then(|lyrics| match &lyrics.text {
            LyricsText::Synced { lines } => {
                let pos_ms = snap.playback_position_ms(now_unix_ms()).unwrap_or(0);
                active_lyric_index(lines, pos_ms)
            }
            LyricsText::Plain { .. } => None,
        });
    (track_id, active_row)
}

fn build_detail_panel_text(state: &UiState, snap: &AppSnapshot) -> Option<String> {
    match state.route {
        Route::AlbumDetail(id) => match state.album_tab {
            AlbumTab::Tracks => None,
            AlbumTab::Credits => {
                let track = snap
                    .now_playing
                    .track
                    .as_ref()
                    .filter(|t| t.album.as_ref().is_some_and(|a| a.id == id))
                    .or_else(|| {
                        state
                            .current_album
                            .as_ref()
                            .filter(|d| d.album.id == id)
                            .and_then(|d| d.tracks.first())
                    });
                Some(track.map_or_else(
                    || "No track metadata available.".to_owned(),
                    format_track_credits,
                ))
            }
            AlbumTab::Lyrics => {
                let playing_from_album = snap
                    .now_playing
                    .track
                    .as_ref()
                    .is_some_and(|t| t.album.as_ref().is_some_and(|a| a.id == id));
                let lyrics = if playing_from_album {
                    snap.now_playing.lyrics.as_ref()
                } else {
                    None
                }
                .or_else(|| {
                    state
                        .current_album
                        .as_ref()
                        .filter(|d| d.album.id == id)
                        .and_then(|d| d.tracks.first())
                        .and_then(|t| state.track_lyrics.get(&t.id).and_then(Option::as_ref))
                });
                Some(match lyrics {
                    Some(l) => match &l.text {
                        LyricsText::Synced { lines } => lines
                            .iter()
                            .map(|line| {
                                format!("[{}] {}", format_duration_ms(line.start_ms), line.text)
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                        LyricsText::Plain { lines } => lines.join("\n"),
                    },
                    None => "No lyrics loaded for this track. Press [L] while playing.".to_owned(),
                })
            }
        },
        Route::ArtistDetail(id) => match state.artist_tab {
            ArtistTab::About => {
                let detail = state.current_artist.as_ref().filter(|d| d.artist.id == id);
                Some(match detail {
                    Some(d) => {
                        let bio = d
                            .bio
                            .as_deref()
                            .unwrap_or("No biography available from server connectors.");
                        let url = d
                            .url
                            .as_deref()
                            .map_or_else(String::new, |u| format!("\n\nURL: {u}"));
                        format!("{}\n\n{bio}{url}", d.artist.name)
                    }
                    None => "Loading artist info...".to_owned(),
                })
            }
            ArtistTab::Overview | ArtistTab::Albums => None,
        },
        _ => None,
    }
}
