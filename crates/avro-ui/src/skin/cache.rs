//! The raster cache, which deliberately lives outside the renderer.
//!
//! A repaint asks the same questions over and over: the same nine controls, in
//! the same state, at the same scale, on every mouse move. Rasterising is not
//! free — `usvg` has to walk the tree and `tiny-skia` has to fill it — so the
//! answer is kept. Keeping it *here* rather than inside [`VectorSkin`] is what
//! keeps the renderer pure enough to test without a cache, and what lets the
//! controller decide when to throw the pixels away (a scale change, a skin
//! change, a settings change).
//!
//! [`VectorSkin`]: crate::skin::VectorSkin
//!
//! The key is `(skin id, asset id, label, state, scale)`. The label belongs in it
//! because the keyboard-mode button's picture depends on the string it shows: two
//! labels are two pictures, and a cache that ignored the label would draw
//! `English`'s tile under `বাংলা`.
use std::collections::HashMap;

use crate::skin::{AssetRef, RgbaImage, SkinError, SkinId, State};

/// What one cached picture is a picture of.
///
/// The scale is part of the key on purpose: a 1× raster must never be handed to
/// a 2× display, and a scale change has to miss rather than resample
/// (`docs/SKIN_FORMAT.md` §4, rule 7).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CacheKey {
    /// Which skin the pixels came from.
    pub skin: SkinId,
    /// Which control, or `background` / `preview`.
    pub asset: String,
    /// The label string for `keyboard-mode`; `None` for everything else.
    pub label: Option<String>,
    /// The state the control was in.
    pub state: State,
    /// The device scale the pixels were rendered at; always at least 1.
    pub scale: u32,
}

impl CacheKey {
    /// The key for one picture of one skin at one scale.
    #[must_use]
    pub fn new(skin: &SkinId, asset: &AssetRef<'_>, scale: u32) -> Self {
        Self {
            skin: skin.clone(),
            asset: String::from(asset.id),
            label: asset.label.map(String::from),
            state: asset.state,
            scale,
        }
    }
}

/// Rasterised assets, and the two counters that prove the cache is working.
///
/// The counters are not decoration: a cache that misses every time looks exactly
/// like a working cache until someone measures, and the sharpness tests assert on
/// them (a scale change must miss; asking twice for the same picture must hit).
#[derive(Debug, Default)]
pub struct RenderCache {
    images: HashMap<CacheKey, RgbaImage>,
    hits: u64,
    misses: u64,
}

impl RenderCache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many requests were answered from memory.
    #[must_use]
    pub fn hits(&self) -> u64 {
        self.hits
    }

    /// How many requests had to rasterise.
    #[must_use]
    pub fn misses(&self) -> u64 {
        self.misses
    }

    /// How many pictures are held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.images.len()
    }

    /// Whether nothing is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }

    /// The picture for `key`, if it is held. Does not count as a hit: a peek is
    /// not a request.
    #[must_use]
    pub fn get(&self, key: &CacheKey) -> Option<&RgbaImage> {
        self.images.get(key)
    }

    /// Drops every picture, which is what a skin or scale change does.
    pub fn clear(&mut self) {
        self.images.clear();
    }

    /// The picture for `key`, rasterising it with `render` on a miss.
    ///
    /// # Errors
    ///
    /// Whatever `render` returns. A failed render is not cached, so a fixed skin
    /// is picked up on the next request.
    pub fn get_or_render<F>(&mut self, key: CacheKey, render: F) -> Result<&RgbaImage, SkinError>
    where
        F: FnOnce() -> Result<RgbaImage, SkinError>,
    {
        if self.images.contains_key(&key) {
            self.hits += 1;
            return Ok(&self.images[&key]);
        }
        let image = render()?;
        self.misses += 1;
        Ok(self.images.entry(key).or_insert(image))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skin::{AssetRef, State};

    fn key(scale: u32) -> CacheKey {
        let skin = SkinId::new("Default");
        let asset = AssetRef::new("tools", State::Normal, None);
        CacheKey::new(&skin, &asset, scale)
    }

    fn image(pixels: &[u8]) -> RgbaImage {
        RgbaImage {
            width: 1,
            height: 1,
            pixels: pixels.to_vec(),
        }
    }

    #[test]
    fn a_second_request_for_the_same_picture_is_a_hit() {
        let mut cache = RenderCache::new();
        let first = cache
            .get_or_render(key(1), || Ok(image(&[1, 2, 3, 4])))
            .expect("the first render works");
        assert_eq!(first.pixels, vec![1, 2, 3, 4]);
        assert_eq!((cache.hits(), cache.misses()), (0, 1));

        let second = cache
            .get_or_render(key(1), || {
                panic!("a hit must not rasterise");
            })
            .expect("the second request is served from memory");
        assert_eq!(second.pixels, vec![1, 2, 3, 4]);
        assert_eq!((cache.hits(), cache.misses()), (1, 1));
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn a_scale_change_is_never_a_hit() {
        // The sharpness contract: the 1x pixels must not be reused at 2x.
        let mut cache = RenderCache::new();
        cache
            .get_or_render(key(1), || Ok(image(&[1, 1, 1, 1])))
            .expect("1x renders");
        cache
            .get_or_render(key(2), || Ok(image(&[2, 2, 2, 2])))
            .expect("2x renders");
        assert_eq!((cache.hits(), cache.misses()), (0, 2));
        assert_eq!(cache.len(), 2);
        assert_eq!(
            cache.get(&key(2)).expect("2x is held").pixels,
            vec![2, 2, 2, 2]
        );
    }

    #[test]
    fn a_failed_render_is_not_cached() {
        let mut cache = RenderCache::new();
        let error = cache
            .get_or_render(key(1), || Err(SkinError::BadScale(0)))
            .unwrap_err();
        assert_eq!(error, SkinError::BadScale(0));
        assert!(cache.is_empty());
        assert_eq!((cache.hits(), cache.misses()), (0, 0));

        // The next request renders again, which is how a fixed skin is picked up.
        cache
            .get_or_render(key(1), || Ok(image(&[9, 9, 9, 9])))
            .expect("the fixed render works");
        assert_eq!((cache.hits(), cache.misses()), (0, 1));
    }

    #[test]
    fn the_label_is_part_of_the_key() {
        let skin = SkinId::new("Default");
        let english = AssetRef::new("keyboard-mode", State::Normal, Some("English"));
        let bangla = AssetRef::new("keyboard-mode", State::Normal, Some("বাংলা"));
        assert_ne!(
            CacheKey::new(&skin, &english, 1),
            CacheKey::new(&skin, &bangla, 1),
            "two labels are two pictures",
        );
    }

    #[test]
    fn clearing_forgets_everything_but_not_the_counters() {
        let mut cache = RenderCache::new();
        cache
            .get_or_render(key(1), || Ok(image(&[0, 0, 0, 0])))
            .expect("renders");
        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.misses(), 1);
    }
}
