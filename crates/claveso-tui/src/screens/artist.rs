use claveso_core::Command;
use claveso_core::format as fmt;
use claveso_core::i18n::Locale;
use claveso_core::protocol::{
    Album, Artist, AutoplaySeed, EnabledConnector, FavoriteKind, Id, Track,
};

use super::{Action, Row, ScreenView, Tabs, play_track, related_status_key};
use crate::state::{AppState, ArtistTab, Detail, RelatedSection, Route};

pub(crate) fn view(state: &AppState, id: Id) -> ScreenView {
    let l = state.snapshot.ui.locale();
    let Detail::Artist(detail) = &state.library.detail else {
        return ScreenView::loading(l, &l.t("common.artist").to_string());
    };
    if detail.artist.id != id {
        return ScreenView::loading(l, &l.t("common.artist").to_string());
    }
    let mut out = ScreenView::new(
        detail.artist.name.clone(),
        l.t("common.in_your_library")
            .arg("count", l.count("format.albums", detail.albums.len())),
    );
    out.tabs = Some(Tabs {
        labels: ArtistTab::ALL.iter().map(|t| t.label(l)).collect(),
        selected: ArtistTab::ALL
            .iter()
            .position(|t| *t == state.artist_tab)
            .unwrap_or(0),
    });
    out.rows.push(Row::new(
        format!("✦ {}", l.t("common.autoplay")),
        "",
        Action::command(Command::Autoplay {
            seed: AutoplaySeed::Artist {
                id: detail.artist.id,
            },
            limit: None,
        }),
    ));
    match state.artist_tab {
        ArtistTab::Overview => {
            out.intro = Some(fmt::bio_preview(l, detail.bio.as_deref()));
            out.rows.push(favorite_row(l, &detail.artist));
            out.rows.extend(top_tracks_rows(
                l,
                &state.library.top_tracks,
                state.server_connectors(),
            ));
            out.rows.extend(similar_artists_rows(
                l,
                &state.library.similar_artists,
                state.server_connectors(),
            ));
            out.rows.extend(albums(l, &detail.albums));
        }
        ArtistTab::Albums => {
            out.rows.push(favorite_row(l, &detail.artist));
            out.rows.extend(albums(l, &detail.albums));
        }
        ArtistTab::About => {
            let mut about = fmt::bio(l, detail.bio.as_deref());
            if let Some(url) = &detail.url {
                about.push_str("\n\n");
                about.push_str(url);
            }
            out.intro = Some(about);
        }
    }
    out
}

fn favorite_row(l: Locale, artist: &Artist) -> Row {
    Row::new(l.t("common.favorite"), "", Action::None).favorite(
        FavoriteKind::Artist,
        artist.id,
        artist.favorite,
    )
}

fn albums(l: Locale, albums: &[Album]) -> Vec<Row> {
    albums
        .iter()
        .map(|album| {
            Row::new(
                album.title.clone(),
                format!(
                    "{} · {}",
                    album.release_date.as_deref().unwrap_or("—"),
                    l.count("format.tracks", album.track_count)
                ),
                Action::Go(Route::AlbumDetail(album.id)),
            )
            .favorite(FavoriteKind::Album, album.id, album.favorite)
        })
        .collect()
}

fn source_row(l: Locale, sources: &[String], connectors: &[EnabledConnector]) -> Option<Row> {
    fmt::related_sources(l, sources, connectors)
        .map(|attribution| Row::new(attribution, "", Action::None))
}

fn top_tracks_rows(
    l: Locale,
    section: &RelatedSection<Track>,
    connectors: &[EnabledConnector],
) -> Vec<Row> {
    let mut rows = vec![Row::new(
        l.t("common.related_top_tracks").to_string(),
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
    if let Some(row) = source_row(l, &section.sources, connectors) {
        rows.push(row);
    }
    rows
}

fn similar_artists_rows(
    l: Locale,
    section: &RelatedSection<Artist>,
    connectors: &[EnabledConnector],
) -> Vec<Row> {
    let mut rows = vec![Row::new(
        l.t("common.related_similar_artists").to_string(),
        "",
        Action::None,
    )];
    if let Some(key) = related_status_key(section) {
        rows.push(Row::new(l.t(key).to_string(), "", Action::None));
    } else {
        rows.extend(section.items.iter().map(|artist| {
            Row::new(
                artist.name.clone(),
                "",
                Action::Go(Route::ArtistDetail(artist.id)),
            )
            .favorite(FavoriteKind::Artist, artist.id, artist.favorite)
        }));
        if section.pending {
            rows.push(Row::new(
                l.t("common.related_pending").to_string(),
                "",
                Action::None,
            ));
        }
    }
    if let Some(row) = source_row(l, &section.sources, connectors) {
        rows.push(row);
    }
    rows
}
