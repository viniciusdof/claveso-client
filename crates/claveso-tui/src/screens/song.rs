use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::protocol::{FavoriteKind, Id, Lyrics, LyricsText, Track};

use super::{Action, Row, ScreenView, Tabs, play_track};
use crate::state::{AppState, Route, SongTab};

const CREDIT_PREVIEW_LIMIT: usize = 3;

pub(crate) fn view(state: &AppState, id: Id) -> ScreenView {
    let Some(track) = state.resolve_track(id) else {
        return ScreenView::loading("Track");
    };
    let mut out = ScreenView::new(
        track.title.clone(),
        format!(
            "{} · {} · {} · {}",
            fmt::artists(&track.artists),
            track.album.as_ref().map_or("Single", |a| a.title.as_str()),
            fmt::duration_ms(fmt::track_duration_ms(track)),
            fmt::audio_spec(track)
        ),
    );
    out.tabs = Some(Tabs {
        labels: SongTab::ALL.iter().map(|t| t.label()).collect(),
        selected: SongTab::ALL
            .iter()
            .position(|t| *t == state.song_tab)
            .unwrap_or(0),
    });
    out.rows
        .push(Row::new("▶ Play", "", play_track(id)).track(id).favorite(
            FavoriteKind::Track,
            track.id,
            track.favorite,
        ));
    if let Some(album) = &track.album {
        out.rows.push(Row::new(
            format!("Album: {}", album.title),
            "",
            Action::Go(Route::AlbumDetail(album.id)),
        ));
    }
    out.rows.extend(
        track
            .credits
            .iter()
            .take(CREDIT_PREVIEW_LIMIT)
            .map(|credit| credit_row(credit.artist.name.clone(), credit)),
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
                .extend(lyrics_rows(lyrics, is_current.then_some(position)).0);
        }
        SongTab::Credits => {
            if track.credits.is_empty() {
                out.rows.push(Row::new(
                    "No detailed credits metadata for this track.",
                    "",
                    Action::None,
                ));
            }
            out.rows.extend(
                track
                    .credits
                    .iter()
                    .map(|credit| credit_row(credit.artist.name.clone(), credit)),
            );
        }
        SongTab::AudioSpec => out.intro = Some(audio_spec(track)),
    }
    out
}

fn credit_row(name: String, credit: &claveso_core::protocol::Credit) -> Row {
    Row::new(
        name,
        fmt::credit_role(credit),
        Action::Go(Route::ArtistDetail(credit.artist.id)),
    )
}

fn audio_spec(track: &Track) -> String {
    format!(
        "Spec: {}\nReplayGain: {}\nGenres: {}",
        fmt::audio_spec(track),
        fmt::replay_gain(track),
        track.genres.join(", ")
    )
}

/// Lyric rows plus the active line; synced lines seek only when `position_ms` is given.
pub(crate) fn lyrics_rows(
    lyrics: Option<&Lyrics>,
    position_ms: Option<u64>,
) -> (Vec<Row>, Option<usize>) {
    let Some(lyrics) = lyrics else {
        return (
            vec![Row::new(
                "No lyrics available for this track.",
                "",
                Action::None,
            )],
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
