use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;

use claveso_core::protocol::Id;
use claveso_core::{Command, CoreHandle, RequestId};
use rune::{Image, ImageCache, Waker};

pub(crate) const COVER_THUMB: u32 = 256;
pub(crate) const COVER_LARGE: u32 = 512;
// Several library pages of decoded covers; older ones are dropped and refetched from the disk cache.
const MAX_IMAGES: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ImageOwner {
    Album,
    Artist,
}

#[derive(Default)]
pub(crate) struct Covers {
    cache: Option<ImageCache>,
    images: HashMap<(ImageOwner, Id, u32), Image>,
    loaded_order: VecDeque<(ImageOwner, Id, u32)>,
    requested: HashSet<(ImageOwner, Id, u32)>,
    request_ids: HashMap<RequestId, (ImageOwner, Id, u32)>,
}

impl Covers {
    pub(super) fn attach(&mut self, waker: Waker) {
        if self.cache.is_none() {
            self.cache = Some(ImageCache::new(waker));
        }
    }

    pub(super) fn clear(&mut self) {
        self.images.clear();
        self.loaded_order.clear();
        self.requested.clear();
        self.request_ids.clear();
    }

    pub(super) fn request(
        &mut self,
        core: Option<&CoreHandle>,
        owner: ImageOwner,
        id: Id,
        size: u32,
    ) {
        let Some(core) = core else {
            return;
        };
        let key = (owner, id, size);
        if self.cache.is_none() || !self.requested.insert(key) {
            return;
        }
        let command = match owner {
            ImageOwner::Album => Command::LoadCover {
                album_id: id,
                size: Some(size),
            },
            ImageOwner::Artist => Command::LoadArtistImage {
                artist_id: id,
                size: Some(size),
            },
        };
        self.request_ids.insert(core.dispatch(command), key);
    }

    pub(super) fn ready(&mut self, request_id: RequestId, path: &Path) {
        let Some(key) = self.request_ids.remove(&request_id) else {
            return;
        };
        let Some(cache) = &self.cache else {
            return;
        };
        let size_pt = f32::from(u16::try_from(key.2).unwrap_or(512));
        if self
            .images
            .insert(key, cache.file_scaled(path, size_pt, 2.0))
            .is_none()
        {
            self.loaded_order.push_back(key);
        }
        while self.loaded_order.len() > MAX_IMAGES {
            if let Some(oldest) = self.loaded_order.pop_front() {
                self.images.remove(&oldest);
                self.requested.remove(&oldest);
            }
        }
    }

    // Cover fetches fail routinely (missing art), so their errors never reach the banner.
    pub(super) fn take_failed(&mut self, request_id: RequestId) -> bool {
        let Some(key) = self.request_ids.remove(&request_id) else {
            return false;
        };
        self.requested.remove(&key);
        true
    }

    pub(crate) fn image(&self, owner: ImageOwner, id: Id, preferred_size: u32) -> Option<&Image> {
        let fallback_size = if preferred_size == COVER_LARGE {
            COVER_THUMB
        } else {
            COVER_LARGE
        };
        [preferred_size, fallback_size]
            .into_iter()
            .find_map(|size| {
                self.images
                    .get(&(owner, id, size))
                    .filter(|img| img.is_ready() && img.error().is_none())
            })
    }

    #[cfg(test)]
    pub(crate) fn has(&self, owner: ImageOwner, id: Id, size: u32) -> bool {
        self.images.contains_key(&(owner, id, size))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn decoded_covers_are_capped_and_evicted_oldest_first() {
        let mut covers = Covers::default();
        covers.attach(Arc::new(|| {}));
        let path = Path::new("missing-cover.jpg");
        for id in 0..=i64::try_from(MAX_IMAGES).unwrap_or(i64::MAX) {
            let key = (ImageOwner::Album, Id::from(id), COVER_THUMB);
            covers.requested.insert(key);
            covers.request_ids.insert(RequestId(0), key);
            covers.ready(RequestId(0), path);
        }
        assert_eq!(covers.images.len(), MAX_IMAGES);
        assert!(!covers.has(ImageOwner::Album, Id::from(0), COVER_THUMB));
        assert!(
            !covers
                .requested
                .contains(&(ImageOwner::Album, Id::from(0), COVER_THUMB))
        );
        assert!(covers.has(ImageOwner::Album, Id::from(1), COVER_THUMB));
    }
}
