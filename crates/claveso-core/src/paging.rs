//! Incremental page accumulation shared by client list views.

use claveso_sdk::protocol::{ArtistListQuery, ListQuery, Page, PageQuery};

/// Largest page size the server accepts.
pub const PAGE_LIMIT: i64 = claveso_sdk::protocol::limits::MAX_PAGE_LIMIT;

/// Album list query for the page starting at `offset`.
#[must_use]
pub fn album_query(offset: Option<i64>) -> ListQuery {
    ListQuery {
        offset,
        limit: Some(PAGE_LIMIT),
        ..ListQuery::default()
    }
}

/// Artist list query for the page starting at `offset`.
#[must_use]
pub fn artist_query(offset: Option<i64>) -> ArtistListQuery {
    ArtistListQuery {
        offset,
        limit: Some(PAGE_LIMIT),
        ..ArtistListQuery::default()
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
    use super::{PAGE_LIMIT, absorb_page, is_page_complete, next_page_offset};
    use claveso_sdk::protocol::Page;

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
}
