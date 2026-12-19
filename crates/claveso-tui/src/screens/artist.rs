use claveso_core::format as fmt;
use claveso_core::i18n::Locale;
use claveso_core::protocol::{Album, Artist, FavoriteKind, Id};

use super::{Action, Row, ScreenView, Tabs};
use crate::state::{AppState, ArtistTab, Detail, Route};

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
    match state.artist_tab {
        ArtistTab::Overview => {
            out.intro = Some(fmt::bio_preview(l, detail.bio.as_deref()));
            out.rows = vec![favorite_row(l, &detail.artist)];
            out.rows.extend(albums(l, &detail.albums));
        }
        ArtistTab::Albums => {
            out.rows = vec![favorite_row(l, &detail.artist)];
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
