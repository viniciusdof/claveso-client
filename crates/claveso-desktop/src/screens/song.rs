use claveso_core::Command;
use claveso_core::protocol::{AutoplaySeed, Id, Track};
use rune::{El, col, row, text};

use crate::icons;
use crate::state::{AppState, RelatedSection, Route, SongTab};
use crate::theme::{MONO_MD, RADIUS, TYPE_BODY_BOLD, TYPE_CAPTION, TYPE_HERO, space};
use crate::widgets::{
    CoverSize, PAGE_LYRICS, TrackRow, cover, lyrics_lines, placeholder_text, primary_button,
    secondary_button, tab, tab_strip, track_row,
};
use claveso_core::format as fmt;

const CREDIT_PREVIEW_LIMIT: usize = 3;

pub(crate) fn view(state: &AppState, id: Id) -> El {
    let p = state.palette();
    let l = state.locale();
    let Some(track) = state.resolve_track(id) else {
        return placeholder_text(
            l.t("common.loading")
                .arg("what", l.t("common.track").to_string().to_lowercase()),
            p,
        );
    };
    let current = state.song_tab;
    let tabs = tab_strip(
        "song-tabs",
        [
            ("Lyrics", l.t("common.lyrics"), SongTab::Lyrics),
            ("Credits", l.t("common.credits"), SongTab::Credits),
            ("Audio Spec", l.t("common.audio_spec"), SongTab::AudioSpec),
        ]
        .map(|(id, label, t)| {
            tab(
                format!("song-tab-{id}"),
                label,
                t == current,
                p,
                move |s: &mut AppState| s.song_tab = t,
            )
        }),
        p,
    );
    let body = match current {
        SongTab::Lyrics => {
            let lyrics = state
                .snapshot
                .now_playing
                .track
                .as_ref()
                .filter(|t| t.id == id)
                .and_then(|_| state.snapshot.now_playing.lyrics.as_ref())
                .or_else(|| state.library.track_lyrics.get(&id).and_then(Option::as_ref));
            lyrics_lines(state, "song-lyrics", lyrics, PAGE_LYRICS)
        }
        SongTab::Credits => credits(state, track),
        SongTab::AudioSpec => audio_spec(state, track),
    };

    col()
        .key("song-detail-view")
        .w_full()
        .gap(space::XXL)
        .child(hero(state, track))
        .child(tabs)
        .child(body)
        .child(similar_tracks(state, &state.library.similar_tracks))
}

fn hero(state: &AppState, track: &Track) -> El {
    let p = state.palette();
    let l = state.locale();
    let id = track.id;
    let single = l.t("common.single").to_string();
    let meta = format!(
        "{} · {} · {} · {}",
        fmt::artists(l, &track.artists),
        track
            .album
            .as_ref()
            .map_or(single.as_str(), |a| a.title.as_str()),
        fmt::duration_ms(fmt::track_duration_ms(track)),
        fmt::audio_spec(track)
    );
    let credits_preview = track
        .credits
        .iter()
        .take(CREDIT_PREVIEW_LIMIT)
        .enumerate()
        .fold(
            col().key("song-credits-preview").gap(space::MD),
            |acc, (idx, credit)| {
                let artist_id = credit.artist.id;
                acc.child(
                    col()
                        .key(format!("song-credit-preview-{idx}"))
                        .role("button")
                        .label(credit.artist.name.clone())
                        .on_press(move |s: &mut AppState| {
                            s.navigate(Route::ArtistDetail(artist_id));
                        })
                        .child(
                            text(credit.artist.name.clone())
                                .font(TYPE_BODY_BOLD)
                                .color(p.fg),
                        )
                        .child(
                            text(fmt::credit_role(l, credit))
                                .font(TYPE_CAPTION)
                                .color(p.faint),
                        ),
                )
            },
        );

    row()
        .key("song-hero")
        .w_full()
        .gap(space::X4)
        .child(cover(
            state,
            track.album.as_ref().map(|a| a.id),
            CoverSize::Hero,
            &track.title,
        ))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(space::LG)
                .child(text(track.title.clone()).font(TYPE_HERO).color(p.fg).wrap())
                .child(text(meta).font(TYPE_CAPTION).color(p.soft).wrap())
                .child(
                    row()
                        .gap(space::MD)
                        .child(primary_button(
                            "song-play",
                            l.t("common.play"),
                            Some(&icons::PLAY),
                            p,
                            move |s: &mut AppState| {
                                s.dispatch(Command::PlayQueue {
                                    tracks: vec![id],
                                    start_index: 0,
                                });
                            },
                        ))
                        .child(secondary_button(
                            "song-autoplay-btn",
                            l.t("common.autoplay"),
                            None,
                            p,
                            move |s: &mut AppState| {
                                s.dispatch(Command::Autoplay {
                                    seed: AutoplaySeed::Track { id },
                                    limit: None,
                                });
                            },
                        )),
                )
                .child(credits_preview),
        )
}

fn credits(state: &AppState, track: &Track) -> El {
    let p = state.palette();
    let l = state.locale();
    let list = col().key("song-credits-full").gap(space::MD);
    if track.credits.is_empty() {
        return list.child(placeholder_text(l.t("common.no_credits"), p));
    }
    track
        .credits
        .iter()
        .enumerate()
        .fold(list, |acc, (idx, credit)| {
            let artist_id = credit.artist.id;
            acc.child(
                row()
                    .key(format!("song-credit-row-{idx}"))
                    .role("button")
                    .label(credit.artist.name.clone())
                    .w_full()
                    .px(space::LG)
                    .py(space::MD)
                    .radius(RADIUS)
                    .fill(p.well)
                    .justify_between()
                    .center_y()
                    .on_press(move |s: &mut AppState| s.navigate(Route::ArtistDetail(artist_id)))
                    .child(
                        text(credit.artist.name.clone())
                            .font(TYPE_BODY_BOLD)
                            .color(p.fg),
                    )
                    .child(
                        text(fmt::credit_role(l, credit))
                            .font(TYPE_CAPTION)
                            .color(p.soft),
                    ),
            )
        })
}

fn audio_spec(state: &AppState, track: &Track) -> El {
    let p = state.palette();
    let l = state.locale();
    let rg = fmt::replay_gain(l, track);
    col()
        .key("song-audio-spec")
        .gap(space::MD)
        .child(
            text(format!(
                "{}: {}",
                l.t("common.spec"),
                fmt::audio_spec(track)
            ))
            .font(MONO_MD)
            .color(p.fg),
        )
        .child(
            text(format!("ReplayGain: {rg}"))
                .font(MONO_MD)
                .color(p.accent),
        )
        .child(
            text(format!(
                "{}: {}",
                l.t("common.genres"),
                track.genres.join(", ")
            ))
            .font(TYPE_CAPTION)
            .color(p.soft),
        )
}

fn similar_tracks(state: &AppState, section: &RelatedSection<Track>) -> El {
    let p = state.palette();
    let l = state.locale();
    let mut out = col().key("song-similar-tracks").gap(space::MD).child(
        text(l.t("common.related_similar_tracks").to_string())
            .font(TYPE_CAPTION)
            .color(p.soft),
    );
    let status = if section.items.is_empty() {
        if !section.loaded {
            Some("common.related_loading")
        } else if section.pending {
            Some("common.related_pending")
        } else {
            Some("common.related_empty")
        }
    } else {
        None
    };
    if let Some(key) = status {
        out = out.child(placeholder_text(l.t(key), p).key("song-similar-status"));
    } else {
        for (idx, track) in section.items.iter().enumerate() {
            let id = track.id;
            out = out.child(track_row(
                state,
                TrackRow {
                    key: format!("song-similar-track-{id}"),
                    track,
                    number: Some(idx),
                    show_cover: true,
                    show_spec: false,
                    entry: None,
                },
                move |s: &mut AppState| {
                    s.dispatch(Command::PlayQueue {
                        tracks: vec![id],
                        start_index: 0,
                    });
                },
            ));
        }
        if section.pending {
            out = out.child(
                text(l.t("common.related_pending").to_string())
                    .font(TYPE_CAPTION)
                    .color(p.faint)
                    .key("song-similar-pending"),
            );
        }
    }
    if let Some(attribution) = fmt::related_sources(l, &section.sources, state.server_connectors())
    {
        out = out.child(text(attribution).font(TYPE_CAPTION).color(p.faint));
    }
    out
}
