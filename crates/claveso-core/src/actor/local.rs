use std::sync::Arc;

use super::CoreActor;
use crate::{CacheUsage, CoreError, RequestId};

impl CoreActor {
    pub(super) fn refresh_output_devices(&self, request_id: RequestId) {
        let audio = Arc::clone(&self.audio);
        self.spawn_query(
            request_id,
            async move {
                tokio::task::spawn_blocking(move || audio.output_devices())
                    .await
                    .map_err(|err| CoreError::Audio(err.to_string()))?
            },
            |actor, devices| {
                actor.shared.update_snapshot(|snapshot| {
                    snapshot.playback.output_devices = Arc::new(devices);
                });
            },
        );
    }

    pub(super) fn set_output_device(&mut self, request_id: RequestId, device: Option<String>) {
        if let Err(err) = self
            .settings
            .update(|settings| settings.set_output_device(device.clone()))
        {
            self.emit_error(Some(request_id), err);
            return;
        }
        if let Err(err) = self.audio.set_output_device(device.clone()) {
            self.emit_error(Some(request_id), err);
        }
        self.shared.update_snapshot(|snapshot| {
            snapshot.playback.output_device = device;
        });
    }

    pub(super) fn refresh_cache_usage(&self, request_id: RequestId) {
        match self.store.cache_used_bytes() {
            Ok(used_bytes) => {
                let max_bytes = self.store.max_cover_cache_bytes();
                self.shared.update_snapshot(|snapshot| {
                    snapshot.cache = CacheUsage {
                        used_bytes,
                        max_bytes,
                    };
                });
            }
            Err(err) => self.emit_error(Some(request_id), err),
        }
    }

    pub(super) fn set_cache_limit(&mut self, request_id: RequestId, max_size_mb: u64) {
        if let Err(err) = self
            .settings
            .update(|settings| settings.set_cache_max_size_mb(max_size_mb))
        {
            self.emit_error(Some(request_id), err);
            return;
        }
        self.store
            .set_max_cover_cache_bytes(self.settings.current().cache_max_bytes());
        if let Err(err) = self.store.enforce_cover_budget() {
            self.emit_error(Some(request_id), err);
        }
        self.refresh_cache_usage(request_id);
    }

    pub(super) fn clear_cache(&self, request_id: RequestId) {
        if let Err(err) = self.store.clear_cache() {
            self.emit_error(Some(request_id), err);
        }
        self.refresh_cache_usage(request_id);
    }
}
