use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use gpui::{
    App, AppContext, Entity, ImageCache, ImageCacheError, Img, RenderImage, Resource,
    RetainAllImageCache, Window,
};

use crate::chat::image_budget::{Budget, BYTES, COUNT};

pub struct BoundedImages {
    inner: Entity<RetainAllImageCache>,
    budget: Budget<u64>,
    sources: HashMap<u64, Resource>,
}

thread_local! {
    static SHARED: RefCell<Option<Entity<BoundedImages>>> = const { RefCell::new(None) };
}

pub fn install(cx: &mut App) {
    let inner = RetainAllImageCache::new(cx);
    let cache = cx.new(|_| BoundedImages {
        inner,
        budget: Budget::new(BYTES, COUNT),
        sources: HashMap::new(),
    });
    SHARED.with(|shared| *shared.borrow_mut() = Some(cache));
}

pub fn bounded(image: Img) -> Img {
    SHARED.with(|shared| match shared.borrow().as_ref() {
        Some(cache) => image.image_cache(cache),
        None => image,
    })
}

fn key_of(resource: &Resource) -> u64 {
    let mut hasher = DefaultHasher::new();
    resource.hash(&mut hasher);
    hasher.finish()
}

fn bytes_of(image: &RenderImage) -> u64 {
    (0..image.frame_count())
        .filter_map(|frame| image.as_bytes(frame))
        .map(|bytes| bytes.len() as u64)
        .sum()
}

impl ImageCache for BoundedImages {
    fn load(
        &mut self,
        resource: &Resource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let loaded = self
            .inner
            .update(cx, |inner, cx| inner.load(resource, window, cx));
        let bytes = match &loaded {
            Some(Ok(image)) => Some(bytes_of(image)),
            _ => None,
        };
        let key = key_of(resource);
        self.sources.entry(key).or_insert_with(|| resource.clone());
        let gone: Vec<Resource> = self
            .budget
            .used(&key, bytes)
            .into_iter()
            .filter_map(|key| self.sources.remove(&key))
            .collect();
        if !gone.is_empty() {
            self.inner.update(cx, |inner, cx| {
                for resource in &gone {
                    inner.remove(resource, window, cx);
                }
            });
        }
        loaded
    }
}
