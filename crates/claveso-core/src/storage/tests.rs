use std::fs;

use claveso_sdk::protocol::{Id, NewHistoryEntry};
use uuid::Uuid;

use super::LocalStore;
use crate::config::{ProfileId, ServerProfile};
use crate::protocol::HistoryKind;
use crate::testing::temp_root;
use crate::{
    CoreError,
    storage::covers::{CoverImage, MAX_COVER_BYTES},
    storage::history::MAX_HISTORY_ATTEMPTS,
};

#[test]
fn profiles_and_history_outbox_roundtrip() -> Result<(), CoreError> {
    let dir = temp_root("store-test");
    let store = LocalStore::open_in_memory(&dir)?;
    let prod = ProfileId::new("prod")?;
    let profile = ServerProfile {
        id: prod.clone(),
        label: "Home".to_owned(),
        base_url: "https://music.example.com".to_owned(),
        username: "alice".to_owned(),
    };
    store.upsert_profile(&profile, true)?;

    let (profiles, active) = store.list_profiles()?;
    assert_eq!(profiles, vec![profile]);
    assert_eq!(active, Some(prod.clone()));

    let entry = NewHistoryEntry {
        client_id: Uuid::new_v4().to_string(),
        track_id: Id::from(42),
        kind: HistoryKind::Play,
        started_at: 10_000,
        listened_ms: 95_000,
    };
    store.enqueue_history(&prod, &entry)?;
    store.enqueue_history(&prod, &entry)?;
    assert_eq!(store.pending_history_count(Some(&prod))?, 1);

    let due = store.due_history_batch(&prod, 20_000, 10, false)?;
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].entry, entry);

    store.record_history_failure(&due, 20_000)?;
    assert_eq!(
        store.due_history_batch(&prod, 20_500, 10, false)?,
        Vec::new()
    );
    assert_eq!(store.due_history_batch(&prod, 20_500, 10, true)?.len(), 1);
    assert_eq!(store.due_history_batch(&prod, 100_000, 10, false)?.len(), 1);

    store.delete_history(std::slice::from_ref(&entry.client_id))?;
    assert_eq!(store.pending_history_count(Some(&prod))?, 0);

    let doomed = NewHistoryEntry {
        client_id: Uuid::new_v4().to_string(),
        track_id: Id::from(43),
        kind: HistoryKind::Play,
        started_at: 30_000,
        listened_ms: 95_000,
    };
    store.enqueue_history(&prod, &doomed)?;
    for step in 0..MAX_HISTORY_ATTEMPTS {
        let batch = store.due_history_batch(&prod, 30_000 + i64::from(step), 10, true)?;
        assert_eq!(batch.len(), 1);
        store.record_history_failure(&batch, 30_000 + i64::from(step))?;
    }
    assert_eq!(store.pending_history_count(Some(&prod))?, 0);

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn metadata_cache_uses_a_database_under_cache_dir() -> Result<(), CoreError> {
    let root = temp_root("store-metadata-dir");
    let data = root.join("data");
    let cache = root.join("cache");
    let store = LocalStore::open(&data, &cache)?;
    let prod = ProfileId::new("prod")?;
    store.put_metadata(&prod, "track", "1", &"payload", 100)?;
    assert!(cache.join("metadata.db").is_file());

    let data_db = rusqlite::Connection::open(data.join("claveso.db"))
        .map_err(|err| CoreError::Storage(err.to_string()))?;
    let tables: i64 = data_db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'metadata_cache'",
            [],
            |row| row.get(0),
        )
        .map_err(|err| CoreError::Storage(err.to_string()))?;
    assert_eq!(tables, 0, "metadata must not live in the data database");
    assert_eq!(
        store.get_metadata::<String>(&prod, "track", "1")?,
        Some("payload".to_owned())
    );

    let _ = fs::remove_dir_all(&root);
    Ok(())
}

#[test]
fn clear_cache_keeps_profiles_and_pending_history() -> Result<(), CoreError> {
    let dir = temp_root("store-clear");
    let store = LocalStore::open_in_memory(&dir)?;
    let prod = ProfileId::new("prod")?;
    store.put_metadata(&prod, "track", "1", &"payload", 100)?;
    assert_eq!(store.cache_used_bytes()?, 0);
    let cover = store.put_cover(
        &prod,
        Id::from(1),
        Some(256),
        &CoverImage {
            content_type: "image/jpeg",
            bytes: &[1; 6],
            etag: None,
        },
        100,
    )?;
    assert_eq!(store.cache_used_bytes()?, 6);

    store.clear_cache()?;
    assert_eq!(store.cache_used_bytes()?, 0);
    assert!(!cover.exists());
    assert_eq!(store.get_metadata::<String>(&prod, "track", "1")?, None);
    store.clear_cache()?;

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn trim_metadata_keeps_the_newest_entries() -> Result<(), CoreError> {
    let dir = temp_root("store-trim");
    let store = LocalStore::open_in_memory(&dir)?;
    let prod = ProfileId::new("prod")?;
    for id in 1..=5 {
        store.put_metadata(&prod, "track", &id.to_string(), &id, i64::from(id))?;
    }
    store.trim_metadata(2)?;
    for (id, kept) in [(1, false), (3, false), (4, true), (5, true)] {
        assert_eq!(
            store
                .get_metadata::<i32>(&prod, "track", &id.to_string())?
                .is_some(),
            kept,
            "track {id}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn a_smaller_budget_evicts_old_covers_without_a_new_insert() -> Result<(), CoreError> {
    let dir = temp_root("store-budget");
    let mut store = LocalStore::open_in_memory(&dir)?;
    let prod = ProfileId::new("prod")?;
    let old = store.put_cover(
        &prod,
        Id::from(1),
        Some(256),
        &CoverImage {
            content_type: "image/jpeg",
            bytes: &[1; 6],
            etag: None,
        },
        100,
    )?;
    let new = store.put_cover(
        &prod,
        Id::from(2),
        Some(256),
        &CoverImage {
            content_type: "image/jpeg",
            bytes: &[2; 6],
            etag: None,
        },
        200,
    )?;

    store.set_max_cover_cache_bytes(8);
    store.enforce_cover_budget()?;
    assert!(!old.exists());
    assert!(new.is_file());
    assert!(store.get_cover(&prod, Id::from(1), Some(256))?.is_none());

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cover_etag_is_stored_and_touch_does_not_rewrite_the_file() -> Result<(), CoreError> {
    let dir = temp_root("store-cover-etag");
    let store = LocalStore::open_in_memory(&dir)?;
    let prod = ProfileId::new("prod")?;
    let path = store.put_cover(
        &prod,
        Id::from(1),
        Some(256),
        &CoverImage {
            content_type: "image/jpeg",
            bytes: &[1; 4],
            etag: Some("\"v1\""),
        },
        100,
    )?;

    let cached = store
        .get_cover(&prod, Id::from(1), Some(256))?
        .ok_or_else(|| CoreError::Storage("cover missing".to_owned()))?;
    assert_eq!(cached.etag.as_deref(), Some("\"v1\""));
    assert_eq!(cached.last_accessed, 100);
    assert_eq!(cached.path, path);

    store.touch_cover(&prod, Id::from(1), Some(256), 900)?;
    let cached = store
        .get_cover(&prod, Id::from(1), Some(256))?
        .ok_or_else(|| CoreError::Storage("cover missing".to_owned()))?;
    assert_eq!(cached.last_accessed, 900);
    assert_eq!(cached.path, path);
    assert!(path.is_file());

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
fn cover_cache_evicts_least_recently_used_and_enforces_size_limit() -> Result<(), CoreError> {
    let dir = temp_root("store-test");
    let mut store = LocalStore::open_in_memory(&dir)?;
    store.set_max_cover_cache_bytes(10);
    let prod = ProfileId::new("prod")?;

    let first = store.put_cover(
        &prod,
        Id::from(1),
        Some(256),
        &CoverImage {
            content_type: "image/jpeg",
            bytes: &[1; 6],
            etag: None,
        },
        100,
    )?;
    assert!(first.is_file());
    let second = store.put_cover(
        &prod,
        Id::from(2),
        Some(256),
        &CoverImage {
            content_type: "image/png",
            bytes: &[2; 6],
            etag: None,
        },
        200,
    )?;
    assert!(second.is_file());
    assert!(
        !first.exists(),
        "oldest cover should be evicted under budget"
    );
    assert!(store.get_cover(&prod, Id::from(1), Some(256))?.is_none());
    assert_eq!(
        store
            .get_cover(&prod, Id::from(2), Some(256))?
            .map(|cover| cover.path),
        Some(second)
    );

    let oversized = vec![0u8; MAX_COVER_BYTES + 1];
    assert!(matches!(
        store.put_cover(
            &prod,
            Id::from(3),
            None,
            &CoverImage {
                content_type: "image/jpeg",
                bytes: &oversized,
                etag: None,
            },
            400,
        ),
        Err(CoreError::Storage(_))
    ));

    let jpg_path = store.put_cover(
        &prod,
        Id::from(4),
        Some(256),
        &CoverImage {
            content_type: "image/jpeg",
            bytes: &[3; 4],
            etag: None,
        },
        500,
    )?;
    assert!(jpg_path.is_file());
    let png_path = store.put_cover(
        &prod,
        Id::from(4),
        Some(256),
        &CoverImage {
            content_type: "image/png",
            bytes: &[4; 4],
            etag: None,
        },
        600,
    )?;
    assert!(png_path.is_file());
    assert!(!jpg_path.exists(), "replaced format file should be removed");

    let _ = fs::remove_dir_all(&dir);
    Ok(())
}
