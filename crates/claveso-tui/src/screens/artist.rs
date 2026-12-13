use claveso_core::format as fmt;
use claveso_core::protocol::{Album, Artist, FavoriteKind, Id};

use super::{Action, Row, ScreenView, Tabs};
use crate::state::{AppState, ArtistTab, Detail, Route};

pub(crate) fn view(state: &AppState, id: Id) -> ScreenView {
    let Detail::Artist(detail) = &state.library.detail else {
        return ScreenView::loading("Artist");
    };
    if detail.artist.id != id {
        return ScreenView::loading("Artist");
    }
    let mut out = ScreenView::new(
        detail.artist.name.clone(),
        format!(
            "{} in your library",
            fmt::plural(detail.albums.len(), "album")
        ),
    );
    out.tabs = Some(Tabs {
        labels: ArtistTab::ALL.iter().map(|t| t.label()).collect(),
        selected: ArtistTab::ALL
            .iter()
            .position(|t| *t == state.artist_tab)
            .unwrap_or(0),
    });
    match state.artist_tab {
        ArtistTab::Overview => {
            out.intro = Some(fmt::bio_preview(detail.bio.as_deref()));
            out.rows = vec![favorite_row(&detail.artist)];
            out.rows.extend(albums(&detail.albums));
        }
        ArtistTab::Albums => {
            out.rows = vec![favorite_row(&detail.artist)];
            out.rows.extend(albums(&detail.albums));
        }
        ArtistTab::About => {
            let mut about = fmt::bio(detail.bio.as_deref());
            if let Some(url) = &detail.url {
                about.push_str("\n\n");
                about.push_str(url);
            }
            out.intro = Some(about);
        }
    }
    out
}

fn favorite_row(artist: &Artist) -> Row {
    Row::new("Favorite", "", Action::None).favorite(
        FavoriteKind::Artist,
        artist.id,
        artist.favorite,
    )
}

fn albums(albums: &[Album]) -> Vec<Row> {
    albums
        .iter()
        .map(|album| {
            Row::new(
                album.title.clone(),
                format!(
                    "{} · {}",
                    album.release_date.as_deref().unwrap_or("—"),
                    fmt::plural(album.track_count, "track")
                ),
                Action::Go(Route::AlbumDetail(album.id)),
            )
            .favorite(FavoriteKind::Album, album.id, album.favorite)
        })
        .collect()
}
