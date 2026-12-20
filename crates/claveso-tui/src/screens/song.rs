use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::i18n::Locale;
use claveso_core::protocol::{
    AutoplaySeed, EnabledConnector, FavoriteKind, Id, Lyrics, LyricsText, Track,
};

use super::{Action, Row, ScreenView, Tabs, play_track, related_status_key};
use crate::state::{AppState, RelatedSection, Route, SongTab};

const CREDIT_PREVIEW_LIMIT: usize = 3;

pub(crate) fn view(state: &AppState, id: Id) -> ScreenView {
    let l = state.snapshot.ui.locale();
    let Some(track) = state.resolve_track(id) else {
        return ScreenView::loading(l, &l.t("common.track").to_string());
    };
    let single = l.t("common.single").to_string();
    let mut out = ScreenView::new(
        track.title.clone(),
        format!(
            "{} · {} · {} · {}",
            fmt::artists(l, &track.artists),
            track
                .album
                .as_ref()
                .map_or(single.as_str(), |a| a.title.as_str()),
            fmt::duration_ms(fmt::track_duration_ms(track)),
            fmt::audio_spec(track)
        ),
    );
    out.tabs = Some(Tabs {
        labels: SongTab::ALL.iter().map(|t| t.label(l)).collect(),
        selected: SongTab::ALL
            .iter()
            .position(|t| *t == state.song_tab)
            .unwrap_or(0),
    });
    out.rows.push(
        Row::new(format!("▶ {}", l.t("common.play")), "", play_track(id))
            .track(id)
            .favorite(FavoriteKind::Track, track.id, track.favorite),
    );
    out.rows.push(Row::new(
        format!("✦ {}", l.t("common.autoplay")),
        "",
        Action::command(Command::Autoplay {
            seed: AutoplaySeed::Track { id },
            limit: None,
        }),
    ));
    if let Some(album) = &track.album {
        out.rows.push(Row::new(
            format!("{}: {}", l.t("common.album"), album.title),
            "",
            Action::Go(Route::AlbumDetail(album.id)),
        ));
    }
    out.rows.extend(
        track
            .credits
            .iter()
            .take(CREDIT_PREVIEW_LIMIT)
            .map(|credit| credit_row(l, credit.artist.name.clone(), credit)),
    );
    match state.song_tab {
        SongTab::Lyrics => {
            let is_current = state.current_track_id() == Some(id);
            let lyrics = state
                .snapshot
                .now_playing
                .lyrics
                .as_ref()
                .filter(|_| is_current)
                .or_else(|| state.library.track_lyrics.get(&id).and_then(Option::as_ref));
            let position = state.snapshot.current_position_ms().unwrap_or(0);
            out.rows
                .extend(lyrics_rows(l, lyrics, is_current.then_some(position)).0);
        }
        SongTab::Credits => {
            if track.credits.is_empty() {
                out.rows
                    .push(Row::new(l.t("common.no_credits"), "", Action::None));
            }
            out.rows.extend(
                track
                    .credits
                    .iter()
                    .map(|credit| credit_row(l, credit.artist.name.clone(), credit)),
            );
        }
        SongTab::AudioSpec => out.intro = Some(audio_spec(l, track)),
    }
    out.rows.extend(similar_tracks_rows(
        l,
        &state.library.similar_tracks,
        state.server_connectors(),
    ));
    out
}

fn credit_row(l: Locale, name: String, credit: &claveso_core::protocol::Credit) -> Row {
    Row::new(
        name,
        fmt::credit_role(l, credit),
        Action::Go(Route::ArtistDetail(credit.artist.id)),
    )
}

fn audio_spec(l: Locale, track: &Track) -> String {
    format!(
        "{}: {}\nReplayGain: {}\n{}: {}",
        l.t("common.spec"),
        fmt::audio_spec(track),
        fmt::replay_gain(l, track),
        l.t("common.genres"),
        track.genres.join(", ")
    )
}

/// Lyric rows plus the active line; synced lines seek only when `position_ms` is given.
pub(crate) fn lyrics_rows(
    l: Locale,
    lyrics: Option<&Lyrics>,
    position_ms: Option<u64>,
) -> (Vec<Row>, Option<usize>) {
    let Some(lyrics) = lyrics else {
        return (
            vec![Row::new(l.t("common.no_lyrics"), "", Action::None)],
            None,
        );
    };
    match &lyrics.text {
        LyricsText::Synced { lines } => {
            let active = position_ms.and_then(|pos| fmt::active_lyric_index(lines, pos));
            let rows = lines
                .iter()
                .enumerate()
                .map(|(idx, line)| {
                    let text = if line.text.trim().is_empty() {
                        "···"
                    } else {
                        line.text.as_str()
                    };
                    let prefix = if active == Some(idx) { "▸ " } else { "  " };
                    let action = if position_ms.is_some() {
                        Action::command(Command::Seek {
                            position_ms: line.start_ms,
                        })
                    } else {
                        Action::None
                    };
                    Row::new(
                        format!("{prefix}{text}"),
                        fmt::duration_ms(line.start_ms),
                        action,
                    )
                })
                .collect();
            (rows, active)
        }
        LyricsText::Plain { lines } => (
            lines
                .iter()
                .map(|line| Row::new(line.clone(), "", Action::None))
                .collect(),
            None,
        ),
    }
}

fn similar_tracks_rows(
    l: Locale,
    section: &RelatedSection<Track>,
    connectors: &[EnabledConnector],
) -> Vec<Row> {
    let mut rows = vec![Row::new(
        l.t("common.related_similar_tracks").to_string(),
        "",
        Action::None,
    )];
    if let Some(key) = related_status_key(section) {
        rows.push(Row::new(l.t(key).to_string(), "", Action::None));
    } else {
        rows.extend(section.items.iter().map(|track| {
            Row::new(
                track.title.clone(),
                fmt::artists(l, &track.artists),
                play_track(track.id),
            )
            .track(track.id)
            .favorite(FavoriteKind::Track, track.id, track.favorite)
        }));
        if section.pending {
            rows.push(Row::new(
                l.t("common.related_pending").to_string(),
                "",
                Action::None,
            ));
        }
    }
    if let Some(attribution) = fmt::related_sources(l, &section.sources, connectors) {
        rows.push(Row::new(attribution, "", Action::None));
    }
    rows
}
