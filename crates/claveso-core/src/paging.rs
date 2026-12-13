//! Incremental page accumulation shared by client list views.

use std::collections::HashSet;

use claveso_sdk::protocol::limits::MAX_SEARCH_CANDIDATES;
use claveso_sdk::protocol::{
    AlbumSort, ArtistListQuery, Id, ListQuery, Page, PageQuery, SearchResults, TrackListQuery,
};

/// User-chosen filters shared by the album and artist lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryFilter {
    /// Only items the user favorited.
    pub favorites_only: bool,
    /// Only albums with a track in this genre.
    pub genre: Option<String>,
    /// Only releases from this year.
    pub year: Option<u16>,
    /// Only compilations, only the rest, or both.
    pub compilation: Option<bool>,
    /// Album list order.
    pub sort: AlbumSort,
}

impl LibraryFilter {
    /// Parses `genre:Jazz year:1974 compilation:only`; unknown tokens are ignored.
    #[must_use]
    pub fn parse(input: &str) -> Self {
        let mut filter = Self::default();
        for token in input.split_whitespace() {
            let Some((key, value)) = token.split_once(':') else {
                continue;
            };
            match key {
                "genre" if !value.is_empty() => filter.genre = Some(value.to_owned()),
                "year" => filter.year = value.parse().ok(),
                "compilation" => {
                    filter.compilation = match value {
                        "any" => None,
                        "only" => Some(true),
                        "exclude" => Some(false),
                        _ => filter.compilation,
                    };
                }
                _ => {}
            }
        }
        filter
    }

    /// Renders the genre, year, and compilation filters in the format [`Self::parse`] accepts.
    #[must_use]
    pub fn to_query_string(&self) -> String {
        let mut parts = Vec::new();
        if let Some(genre) = &self.genre {
            parts.push(format!("genre:{genre}"));
        }
        if let Some(year) = self.year {
            parts.push(format!("year:{year}"));
        }
        if let Some(compilation) = self.compilation {
            parts.push(format!(
                "compilation:{}",
                if compilation { "only" } else { "exclude" }
            ));
        }
        parts.join(" ")
    }
}

/// Largest page size the server accepts.
pub const PAGE_LIMIT: i64 = claveso_sdk::protocol::limits::MAX_PAGE_LIMIT;

/// Page size for the track browser, which can hold a whole library.
pub const TRACK_PAGE_LIMIT: i64 = 100;

/// Album list query for the page starting at `offset`.
#[must_use]
pub fn album_query(filter: &LibraryFilter, offset: Option<i64>) -> ListQuery {
    ListQuery {
        favorite: filter.favorites_only.then_some(true),
        genre: filter.genre.clone(),
        year: filter.year,
        compilation: filter.compilation,
        sort: Some(filter.sort),
        offset,
        limit: Some(PAGE_LIMIT),
        ..ListQuery::default()
    }
}

/// Artist list query for the page starting at `offset`.
#[must_use]
pub fn artist_query(filter: &LibraryFilter, offset: Option<i64>) -> ArtistListQuery {
    ArtistListQuery {
        favorite: filter.favorites_only.then_some(true),
        offset,
        limit: Some(PAGE_LIMIT),
        ..ArtistListQuery::default()
    }
}

/// Track list query for the page starting at `offset`.
#[must_use]
pub fn tracks_query(filter: &LibraryFilter, offset: Option<i64>) -> TrackListQuery {
    TrackListQuery {
        favorite: filter.favorites_only.then_some(true),
        genre: filter.genre.clone(),
        year: filter.year,
        compilation: filter.compilation,
        offset,
        limit: Some(TRACK_PAGE_LIMIT),
        ..TrackListQuery::default()
    }
}

/// Unfiltered page query starting at `offset`.
#[must_use]
pub const fn page_query(offset: Option<i64>) -> PageQuery {
    PageQuery {
        offset,
        limit: Some(PAGE_LIMIT),
    }
}

/// Offset of the next search page, or `None` when the ranked results end.
#[must_use]
pub fn next_search_offset(offset: i64, limit: i64, results: &SearchResults) -> Option<i64> {
    let is_full = |len: usize| i64::try_from(len).unwrap_or(i64::MAX) >= limit;
    let next = offset.saturating_add(limit);
    (is_full(results.tracks.len())
        || is_full(results.albums.len())
        || is_full(results.artists.len()))
    .then_some(next)
    .filter(|next| *next < MAX_SEARCH_CANDIDATES)
}

/// Appends a search page to `into`, dropping items that are already listed.
pub fn absorb_search(into: &mut SearchResults, page: SearchResults) {
    let mut tracks: HashSet<Id> = into.tracks.iter().map(|track| track.id).collect();
    into.tracks.extend(
        page.tracks
            .into_iter()
            .filter(|track| tracks.insert(track.id)),
    );
    let mut albums: HashSet<Id> = into.albums.iter().map(|album| album.id).collect();
    into.albums.extend(
        page.albums
            .into_iter()
            .filter(|album| albums.insert(album.id)),
    );
    let mut artists: HashSet<Id> = into.artists.iter().map(|artist| artist.id).collect();
    into.artists.extend(
        page.artists
            .into_iter()
            .filter(|artist| artists.insert(artist.id)),
    );
}

/// Offset of the next page while the server total is ahead of `cursor`.
#[must_use]
pub fn next_page_offset(total: i64, cursor: i64) -> Option<i64> {
    (total > cursor).then_some(cursor)
}

/// Whether a list ending at `cursor` already covers its known nonzero `total`.
#[must_use]
pub fn is_page_complete(total: i64, cursor: i64) -> bool {
    total > 0 && cursor >= total
}

/// Merges `page` into `items`, replacing them on page zero and ignoring pages that do not follow `cursor`.
pub fn absorb_page<T>(
    items: &mut Vec<T>,
    total: &mut i64,
    cursor: &mut i64,
    page: Page<T>,
) -> bool {
    if page.offset != 0 && page.offset != *cursor {
        return false;
    }
    let end = page
        .offset
        .saturating_add(i64::try_from(page.items.len()).unwrap_or(i64::MAX));
    if page.offset == 0 {
        items.clear();
    }
    items.extend(page.items);
    *total = page.total;
    *cursor = end;
    true
}

#[cfg(test)]
mod tests {
    use super::{
        LibraryFilter, PAGE_LIMIT, absorb_page, absorb_search, album_query, artist_query,
        is_page_complete, next_page_offset, next_search_offset, tracks_query,
    };
    use claveso_sdk::protocol::{AlbumSort, Page, SearchResults};

    fn page(offset: i64, total: i64, items: &[u32]) -> Page<u32> {
        Page {
            items: items.to_vec(),
            total,
            offset,
            limit: PAGE_LIMIT,
        }
    }

    #[test]
    fn appends_pages_in_order_and_ignores_stale_ones() {
        let mut items = Vec::new();
        let mut total = 0;
        let mut cursor = 0;
        assert!(absorb_page(
            &mut items,
            &mut total,
            &mut cursor,
            page(0, 5, &[1, 2])
        ));
        assert_eq!((items.clone(), total, cursor), (vec![1, 2], 5, 2));
        assert!(absorb_page(
            &mut items,
            &mut total,
            &mut cursor,
            page(2, 5, &[3, 4])
        ));
        assert_eq!((items.clone(), total, cursor), (vec![1, 2, 3, 4], 5, 4));
        assert!(!absorb_page(
            &mut items,
            &mut total,
            &mut cursor,
            page(2, 5, &[3, 4])
        ));
        assert_eq!(items, vec![1, 2, 3, 4]);
        assert!(absorb_page(
            &mut items,
            &mut total,
            &mut cursor,
            page(0, 9, &[7])
        ));
        assert_eq!((items.clone(), total, cursor), (vec![7], 9, 1));
        assert_eq!(next_page_offset(total, cursor), Some(1));
        assert_eq!(next_page_offset(1, 1), None);
        assert!(!is_page_complete(0, 0));
        assert!(!is_page_complete(5, 4));
        assert!(is_page_complete(1, 1));
    }

    #[test]
    fn library_filter_roundtrips_through_its_query_string() {
        let filter = LibraryFilter::parse("genre:Jazz year:1974 compilation:only favorites:true");
        assert_eq!(filter.genre.as_deref(), Some("Jazz"));
        assert_eq!(filter.year, Some(1974));
        assert_eq!(filter.compilation, Some(true));
        assert!(!filter.favorites_only);
        assert_eq!(
            filter.to_query_string(),
            "genre:Jazz year:1974 compilation:only"
        );

        let excluded = LibraryFilter::parse("compilation:exclude year:abc");
        assert_eq!(excluded.compilation, Some(false));
        assert_eq!(excluded.year, None);
        assert_eq!(LibraryFilter::parse("genre:").genre, None);
    }

    #[test]
    fn search_pages_continue_until_the_ranked_cap() {
        use crate::testing::{album, artist_ref, track};

        let by = artist_ref(1, "Artist");
        let on = album(2, "Album", &by);
        let one = track(3, "Track", &on);
        let page = |count: usize| SearchResults {
            tracks: vec![one.clone(); count],
            albums: Vec::new(),
            artists: Vec::new(),
        };
        assert_eq!(next_search_offset(0, 25, &page(25)), Some(25));
        assert_eq!(next_search_offset(0, 25, &page(24)), None);
        assert_eq!(next_search_offset(950, 25, &page(25)), Some(975));
        assert_eq!(next_search_offset(975, 25, &page(25)), None);
        assert_eq!(next_search_offset(0, 25, &SearchResults::default()), None);

        let mut results = page(2);
        absorb_search(&mut results, page(2));
        assert_eq!(results.tracks.len(), 2);
    }

    #[test]
    fn library_filters_reach_the_album_and_artist_queries() {
        let filter = LibraryFilter {
            favorites_only: true,
            genre: Some("Jazz".to_owned()),
            year: Some(1974),
            compilation: Some(false),
            sort: AlbumSort::Artist,
        };
        let albums = album_query(&filter, Some(500));
        assert_eq!(albums.favorite, Some(true));
        assert_eq!(albums.genre.as_deref(), Some("Jazz"));
        assert_eq!(albums.year, Some(1974));
        assert_eq!(albums.compilation, Some(false));
        assert_eq!(albums.sort, Some(AlbumSort::Artist));
        assert_eq!(albums.offset, Some(500));
        assert_eq!(albums.limit, Some(PAGE_LIMIT));

        let artists = artist_query(&filter, None);
        assert_eq!(artists.favorite, Some(true));
        assert_eq!(artists.offset, None);

        let empty = artist_query(&LibraryFilter::default(), Some(50));
        assert_eq!(empty.favorite, None);

        let tracks = tracks_query(&filter, Some(100));
        assert_eq!(tracks.favorite, Some(true));
        assert_eq!(tracks.genre.as_deref(), Some("Jazz"));
        assert_eq!(tracks.year, Some(1974));
        assert_eq!(tracks.compilation, Some(false));
        assert_eq!(tracks.offset, Some(100));
    }
}
