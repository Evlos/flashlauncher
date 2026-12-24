//! Thread-safe LRU-ish icon cache. The UI thread only ever calls `peek`/`get`
//! (never disk I/O); a background worker calls `extract_and_cache` and bumps
//! the diagnostic extraction counter.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use gpui::RenderImage;

use crate::launcher::extract_icon_bgra;

pub const ICON_EXTRACTION_SIZE: u32 = 48;
pub const MAX_CACHED_ICONS: usize = 4096;

pub struct IconCache {
    inner: Mutex<HashMap<PathBuf, Arc<RenderImage>>>,
    extractions: AtomicUsize,
    max_entries: usize,
}

impl Default for IconCache {
    fn default() -> Self {
        Self::new()
    }
}

impl IconCache {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
            extractions: AtomicUsize::new(0),
            max_entries: MAX_CACHED_ICONS,
        }
    }

    pub fn with_capacity(max_entries: usize) -> Self {
        Self {
            inner: Mutex::new(HashMap::new()),
            extractions: AtomicUsize::new(0),
            max_entries,
        }
    }

    /// UI-thread safe lookup. Never touches the filesystem.
    pub fn peek(&self, path: &Path) -> Option<Arc<RenderImage>> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.get(path).cloned()
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn extraction_count(&self) -> usize {
        self.extractions.load(Ordering::Relaxed)
    }

    pub fn clear(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Background-worker only: extract an icon (if not already cached) and
    /// store it. Returns the cached image on success.
    pub fn extract_and_cache(&self, path: &Path) -> Option<Arc<RenderImage>> {
        if let Some(existing) = self.peek(path) {
            return Some(existing);
        }
        self.extractions.fetch_add(1, Ordering::Relaxed);
        let (w, h, bgra) = extract_icon_bgra(path, ICON_EXTRACTION_SIZE)?;
        let image = render_image_from_bgra(w, h, bgra)?;
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard.get(path) {
            return Some(existing.clone());
        }
        if guard.len() >= self.max_entries {
            guard.clear();
        }
        guard.insert(path.to_path_buf(), image.clone());
        Some(image)
    }

    /// Insert pre-built image (used by tests).
    pub fn insert(&self, path: PathBuf, image: Arc<RenderImage>) {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path, image);
    }
}

/// Build a GPUI image from straight-alpha BGRA pixels.
/// GPUI's `RenderImage` expects BGRA byte order inside the image buffer.
pub fn render_image_from_bgra(width: u32, height: u32, bgra: Vec<u8>) -> Option<Arc<RenderImage>> {
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if bgra.len() != expected {
        return None;
    }
    let buffer = image::RgbaImage::from_raw(width, height, bgra)?;
    let frame = image::Frame::new(buffer);
    Some(Arc::new(RenderImage::new([frame])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_render_image_and_rejects_bad_sizes() {
        let px = vec![255u8; 4 * 4 * 4];
        let image = render_image_from_bgra(4, 4, px).unwrap();
        let size = image.size(0);
        assert_eq!(size.width.0, 4);
        assert_eq!(size.height.0, 4);
        assert_eq!(image.as_bytes(0).unwrap().len(), 4 * 4 * 4);
        assert!(render_image_from_bgra(4, 4, vec![0u8; 10]).is_none());
    }

    #[test]
    fn peek_never_extracts_and_worker_caches() {
        let cache = IconCache::with_capacity(2);
        let exe = std::env::current_exe().unwrap();
        assert!(cache.peek(&exe).is_none());
        assert_eq!(cache.extraction_count(), 0);
        assert_eq!(cache.len(), 0);

        let image = cache.extract_and_cache(&exe).expect("icon");
        assert_eq!(cache.extraction_count(), 1);
        assert_eq!(cache.len(), 1);
        assert!(cache.peek(&exe).is_some());

        // Cached: no second extraction.
        let again = cache.extract_and_cache(&exe).unwrap();
        assert_eq!(again.size(0).width.0, image.size(0).width.0);
        assert_eq!(cache.extraction_count(), 1);

        // Cache cap clears old entries instead of growing forever.
        let mut paths = Vec::new();
        for i in 0..3 {
            let p = std::env::temp_dir().join(format!("fresh-missing-{i}.exe"));
            let _ = cache.extract_and_cache(&p);
            paths.push(p);
        }
        assert!(cache.len() <= 2);
    }

    #[test]
    fn peek_is_pure_lookup_and_does_not_bump_counter() {
        let cache = IconCache::new();
        let exe = std::env::current_exe().unwrap();
        let before = cache.extraction_count();
        for _ in 0..100 {
            let _ = cache.peek(&exe);
        }
        assert_eq!(cache.extraction_count(), before);
        assert_eq!(cache.extraction_count(), 0);
    }
}
