use claveso_core::protocol::{Favorite, FavoriteKind, Id};

use super::{AppState, Detail};

impl AppState {
    pub(super) fn apply_favorite(&mut self, kind: FavoriteKind, id: Id, favorite: bool) {
        match kind {
            FavoriteKind::Album => self.patch_album(id, favorite),
            FavoriteKind::Artist => self.patch_artist(id, favorite),
            FavoriteKind::Track => self.patch_track(id, favorite),
        }
        self.patch_favorite_list(kind, id, favorite);
    }

    fn patch_favorite_list(&mut self, kind: FavoriteKind, id: Id, favorite: bool) {
        for item in &mut self.library.favorites {
            match item {
                Favorite::Track { track } if kind == FavoriteKind::Track && track.id == id => {
                    track.favorite = favorite;
                }
                Favorite::Album { album } if kind == FavoriteKind::Album && album.id == id => {
                    album.favorite = favorite;
                }
                Favorite::Artist { artist } if kind == FavoriteKind::Artist && artist.id == id => {
                    artist.favorite = favorite;
                }
                _ => {}
            }
        }
    }

    fn patch_album(&mut self, id: Id, favorite: bool) {
        for album in self.library.albums.iter_mut().filter(|a| a.id == id) {
            album.favorite = favorite;
        }
        if let Detail::Album(detail) = &mut self.library.detail
            && detail.album.id == id
        {
            detail.album.favorite = favorite;
        }
        if let Detail::Artist(detail) = &mut self.library.detail
            && let Some(album) = detail.albums.iter_mut().find(|a| a.id == id)
        {
            album.favorite = favorite;
        }
        if let Some(results) = &mut self.library.search_results
            && let Some(album) = results.albums.iter_mut().find(|a| a.id == id)
        {
            album.favorite = favorite;
        }
    }

    fn patch_artist(&mut self, id: Id, favorite: bool) {
        for artist in self.library.artists.iter_mut().filter(|a| a.id == id) {
            artist.favorite = favorite;
        }
        if let Detail::Artist(detail) = &mut self.library.detail
            && detail.artist.id == id
        {
            detail.artist.favorite = favorite;
        }
        if let Some(results) = &mut self.library.search_results
            && let Some(artist) = results.artists.iter_mut().find(|a| a.id == id)
        {
            artist.favorite = favorite;
        }
    }

    fn patch_track(&mut self, id: Id, favorite: bool) {
        if let Some(track) = self.library.track_cache.get_mut(&id) {
            track.favorite = favorite;
        }
        for track in self
            .library
            .tracks
            .iter_mut()
            .filter(|track| track.id == id)
        {
            track.favorite = favorite;
        }
        if let Detail::Album(detail) = &mut self.library.detail
            && let Some(track) = detail.tracks.iter_mut().find(|t| t.id == id)
        {
            track.favorite = favorite;
        }
        if let Detail::Playlist(detail) = &mut self.library.detail
            && let Some(track) = detail
                .entries
                .iter_mut()
                .filter_map(|entry| entry.track.as_mut())
                .find(|t| t.id == id)
        {
            track.favorite = favorite;
        }
        if let Some(results) = &mut self.library.search_results
            && let Some(track) = results.tracks.iter_mut().find(|t| t.id == id)
        {
            track.favorite = favorite;
        }
        for entry in &mut self.library.history {
            if let Some(track) = &mut entry.track
                && track.id == id
            {
                track.favorite = favorite;
            }
        }
    }
}
