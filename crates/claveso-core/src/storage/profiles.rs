use std::fs;

use rusqlite::params;

use super::{LocalStore, storage_err};
use crate::CoreError;
use crate::config::{ProfileId, ServerProfile};

impl LocalStore {
    /// Lists all configured profiles along with the active profile id if set.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on query failure.
    pub fn list_profiles(&self) -> Result<(Vec<ServerProfile>, Option<ProfileId>), CoreError> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare("SELECT id, label, base_url, username, active FROM profiles ORDER BY id")
            .map_err(storage_err)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            })
            .map_err(storage_err)?;

        let mut profiles = Vec::new();
        let mut active_id = None;
        for row in rows {
            let (raw_id, label, base_url, username, active) = row.map_err(storage_err)?;
            let id = ProfileId::new(raw_id)?;
            if active != 0 {
                active_id = Some(id.clone());
            }
            profiles.push(ServerProfile {
                id,
                label,
                base_url,
                username,
            });
        }
        Ok((profiles, active_id))
    }

    /// Inserts or updates a server profile and optionally marks it active.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on write failure.
    pub fn upsert_profile(
        &self,
        profile: &ServerProfile,
        set_active: bool,
    ) -> Result<(), CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        if set_active {
            tx.execute("UPDATE profiles SET active = 0", [])
                .map_err(storage_err)?;
        }
        tx.execute(
            "INSERT INTO profiles (id, label, base_url, username, active)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                label = excluded.label,
                base_url = excluded.base_url,
                username = excluded.username,
                active = CASE WHEN ?5 = 1 THEN 1 ELSE profiles.active END",
            params![
                profile.id.as_str(),
                profile.label,
                profile.base_url,
                profile.username,
                i64::from(set_active),
            ],
        )
        .map_err(storage_err)?;
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    /// Marks `profile_id` as the active profile.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on write failure.
    pub fn set_active_profile(&self, profile_id: &ProfileId) -> Result<(), CoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        tx.execute("UPDATE profiles SET active = 0", [])
            .map_err(storage_err)?;
        tx.execute(
            "UPDATE profiles SET active = 1 WHERE id = ?1",
            params![profile_id.as_str()],
        )
        .map_err(storage_err)?;
        tx.commit().map_err(storage_err)?;
        Ok(())
    }

    /// Deletes a profile and its cached metadata, covers, and pending history rows.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Storage`] on write failure.
    pub fn remove_profile(&self, profile_id: &ProfileId) -> Result<(), CoreError> {
        {
            let metadata = self.metadata_lock()?;
            metadata
                .execute(
                    "DELETE FROM metadata_cache WHERE profile_id = ?1",
                    params![profile_id.as_str()],
                )
                .map_err(storage_err)?;
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction().map_err(storage_err)?;
        tx.execute(
            "DELETE FROM profiles WHERE id = ?1",
            params![profile_id.as_str()],
        )
        .map_err(storage_err)?;
        tx.execute(
            "DELETE FROM pending_history WHERE profile_id = ?1",
            params![profile_id.as_str()],
        )
        .map_err(storage_err)?;
        tx.execute(
            "DELETE FROM cover_cache WHERE profile_id = ?1",
            params![profile_id.as_str()],
        )
        .map_err(storage_err)?;
        tx.commit().map_err(storage_err)?;

        let profile_covers = self.profile_cover_dir(profile_id);
        if profile_covers.exists() {
            let _ = fs::remove_dir_all(profile_covers);
        }
        Ok(())
    }
}
