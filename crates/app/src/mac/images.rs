use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    img, AnyWindowHandle, App, AppContext, Context, Entity, EntityId, ImageCacheError, ImageSource,
    Img, ObjectFit, RenderImage, StyledImage, Task, Window,
};
use image::Frame;
use objc2_app_kit::NSWindowOcclusionState;

use crate::chat::image_budget::{Budget, BYTES, COUNT};
use crate::chat::image_fit::{self, FileStamp, Fit, Room};
use crate::chat::image_sweep::Sweeper;

const REDRAWN: Duration = Duration::from_secs(1);

#[derive(Clone, PartialEq, Eq, Hash)]
enum Origin {
    File(FileStamp),
    Memory { id: u64, of: Option<PathBuf> },
}

impl Origin {
    fn same_thing(&self, other: &Origin) -> bool {
        match (self, other) {
            (Origin::File(a), Origin::File(b)) => a.path == b.path,
            (Origin::Memory { id: a, of: x }, Origin::Memory { id: b, of: y }) => {
                x == y && (x.is_some() || a == b)
            }
            _ => false,
        }
    }
}

type Key = (Origin, Room);

#[derive(Clone)]
enum Data {
    File(PathBuf),
    Memory(Arc<gpui::Image>),
}

type Shown = Result<Arc<RenderImage>, ImageCacheError>;

type Again = Option<(FileStamp, Instant)>;

enum Item {
    Loading {
        waiting: HashSet<EntityId>,
        _task: Task<()>,
    },
    Done(Shown),
}

pub struct BoundedImages {
    items: HashMap<Key, Item>,
    budget: Budget<Key>,
    replaced: HashSet<Key>,
    stale: HashMap<PathBuf, HashSet<EntityId>>,
    sweeper: Sweeper<AnyWindowHandle>,
    on_screen: fn(&Window) -> bool,
    sweeping: Option<Task<()>>,
}

thread_local! {
    static SHARED: RefCell<Option<Entity<BoundedImages>>> = const { RefCell::new(None) };
}

fn shared() -> Option<Entity<BoundedImages>> {
    SHARED.with(|shared| shared.borrow().clone())
}

fn on_screen(window: &Window) -> bool {
    crate::mac::capture::ns_window(window).is_some_and(|window| {
        window.isVisible()
            && window
                .occlusionState()
                .contains(NSWindowOcclusionState::Visible)
    })
}

pub fn install(cx: &mut App) {
    install_with(cx, BYTES, on_screen);
}

fn install_with(cx: &mut App, bytes: u64, on_screen: fn(&Window) -> bool) {
    let cache = cx.new(|_| BoundedImages {
        items: HashMap::new(),
        budget: Budget::new(bytes, COUNT),
        replaced: HashSet::new(),
        stale: HashMap::new(),
        sweeper: Sweeper::default(),
        on_screen,
        sweeping: None,
    });
    SHARED.with(|shared| *shared.borrow_mut() = Some(cache));
    cx.on_window_closed(released).detach();
}

pub fn released(cx: &mut App) {
    let Some(cache) = shared() else {
        return;
    };
    cx.defer(move |cx| cache.update(cx, |cache, cx| cache.changed(cx)));
}

pub fn file(path: &Path, width: f32, height: f32, fit: Fit) -> Img {
    let (stamp, cached_until) = image_fit::stamp_of(path);
    let again = cached_until.map(|until| (stamp.clone(), until));
    let data = Data::File(path.to_path_buf());
    shown(Origin::File(stamp), data, (width, height), fit, again)
}

pub fn memory(
    image: &Arc<gpui::Image>,
    of: Option<&Path>,
    width: f32,
    height: f32,
    fit: Fit,
) -> Img {
    let origin = Origin::Memory {
        id: image.id(),
        of: of.map(Path::to_path_buf),
    };
    let data = Data::Memory(image.clone());
    shown(origin, data, (width, height), fit, None)
}

fn shown(origin: Origin, data: Data, (width, height): (f32, f32), fit: Fit, again: Again) -> Img {
    let object_fit = match fit {
        Fit::Cover => ObjectFit::Cover,
        Fit::Contain => ObjectFit::Contain,
    };
    let Some(cache) = shared() else {
        return match data {
            Data::File(path) => img(path),
            Data::Memory(image) => img(image),
        }
        .object_fit(object_fit);
    };
    let load = move |window: &mut Window, cx: &mut App| {
        let room = Room::new(width, height, window.scale_factor(), fit);
        let key = (origin.clone(), room);
        cache.update(cx, |cache, cx| {
            if let Some((used, until)) = &again {
                cache.look_again(used.clone(), *until, window.current_view(), cx);
            }
            cache.load(key, &data, window, cx)
        })
    };
    img(ImageSource::Custom(Arc::new(load))).object_fit(object_fit)
}

fn bytes_of(image: &RenderImage) -> u64 {
    (0..image.frame_count())
        .filter_map(|frame| image.as_bytes(frame))
        .map(|bytes| bytes.len() as u64)
        .sum()
}

fn failed(error: String) -> ImageCacheError {
    ImageCacheError::Asset(error.into())
}

async fn produce(data: Data, room: Room) -> Shown {
    let read;
    let bytes: &[u8] = match &data {
        Data::File(path) => {
            read = image_fit::read(path).map_err(failed)?;
            &read
        }
        Data::Memory(image) => &image.bytes,
    };
    match image_fit::raster(bytes) {
        Some(format) => image_fit::decode(bytes, format, room),
        None => image_fit::vector(bytes, room),
    }
    .map(|pixels| Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
    .map_err(failed)
}

impl BoundedImages {
    fn load(
        &mut self,
        key: Key,
        data: &Data,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Shown> {
        self.budget.touch(&key);
        let view = window.current_view();
        match self.items.get_mut(&key) {
            Some(Item::Done(result)) => return Some(result.clone()),
            Some(Item::Loading { waiting, .. }) => {
                waiting.insert(view);
            }
            None => {
                let item = Self::start(key.clone(), data.clone(), view, cx);
                self.items.insert(key.clone(), item);
            }
        }
        self.stand_in(&key.0)
    }

    fn start(key: Key, data: Data, view: EntityId, cx: &mut Context<Self>) -> Item {
        let room = key.1;
        let task = cx.spawn(async move |this, cx| {
            let decoded = cx.background_executor().spawn(produce(data, room)).await;
            this.update(cx, |cache, cx| cache.finished(key, decoded, cx))
                .ok();
        });
        Item::Loading {
            waiting: HashSet::from([view]),
            _task: task,
        }
    }

    fn look_again(
        &mut self,
        used: FileStamp,
        until: Instant,
        view: EntityId,
        cx: &mut Context<Self>,
    ) {
        if let Some(views) = self.stale.get_mut(&used.path) {
            views.insert(view);
            return;
        }
        self.stale.insert(used.path.clone(), HashSet::from([view]));
        let wait = until.saturating_duration_since(Instant::now());
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |cache, cx| {
                let Some(views) = cache.stale.remove(&used.path) else {
                    return;
                };
                if image_fit::stamp_now(&used.path) != used {
                    let app: &mut App = cx;
                    for view in views {
                        app.notify(view);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn stand_in(&mut self, origin: &Origin) -> Option<Shown> {
        let (key, image) = self
            .items
            .iter()
            .filter(|((other, _), _)| other.same_thing(origin))
            .filter_map(|(key, item)| match item {
                Item::Done(Ok(image)) => Some((key, image)),
                _ => None,
            })
            .max_by_key(|(_, image)| image.size(0).width.0)
            .map(|(key, image)| (key.clone(), image.clone()))?;
        self.budget.touch(&key);
        Some(Ok(image))
    }

    fn finished(&mut self, key: Key, decoded: Shown, cx: &mut Context<Self>) {
        let Some(Item::Loading { waiting, .. }) = self.items.remove(&key) else {
            return;
        };
        let bytes = decoded.as_ref().map_or(0, |image| bytes_of(image));
        self.items.insert(key.clone(), Item::Done(decoded));
        self.budget.finished(&key, bytes);
        self.replaced.remove(&key);
        let older = self.items.iter().filter(|((origin, _), item)| {
            matches!(item, Item::Done(_)) && origin.same_thing(&key.0) && *origin != key.0
        });
        self.replaced.extend(older.map(|(old, _)| old.clone()));
        let app: &mut App = cx;
        for view in waiting {
            app.notify(view);
        }
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.sweeper.changed();
        self.start_sweep(cx);
    }

    fn start_sweep(&mut self, cx: &mut Context<Self>) {
        let needed = self.budget.over() || !self.replaced.is_empty();
        let mark = self.budget.mark();
        if !self.sweeper.start(mark, needed) {
            return;
        }
        cx.refresh_windows();
        let visible = self.visible(cx);
        self.ask(&visible, mark, cx);
        self.sweeping = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(REDRAWN).await;
            let done = this.update(cx, |cache, cx| cache.try_sweep(mark, cx));
            if !matches!(done, Ok(false)) {
                break;
            }
        }));
    }

    fn visible(&self, cx: &mut Context<Self>) -> Vec<AnyWindowHandle> {
        let on_screen = self.on_screen;
        cx.windows()
            .into_iter()
            .filter(|handle| {
                handle
                    .update(cx, |_, window, _| on_screen(window))
                    .unwrap_or(false)
            })
            .collect()
    }

    fn ask(&mut self, visible: &[AnyWindowHandle], mark: u64, cx: &mut Context<Self>) {
        for handle in self.sweeper.ask(visible) {
            let cache = cx.weak_entity();
            handle
                .update(cx, move |_, window, _| {
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |window, cx| {
                            let drawn = window.window_handle();
                            cache
                                .update(cx, |cache, _| cache.sweeper.drew(mark, drawn))
                                .ok();
                        });
                    });
                })
                .ok();
        }
    }

    fn try_sweep(&mut self, mark: u64, cx: &mut Context<Self>) -> bool {
        let visible = self.visible(cx);
        if self.sweeper.due(&visible).is_none() {
            self.ask(&visible, mark, cx);
            return self.sweeper.gave_up();
        }
        self.sweep(mark, cx);
        self.start_sweep(cx);
        true
    }

    fn sweep(&mut self, mark: u64, cx: &mut Context<Self>) {
        let replaced: Vec<Key> = self.replaced.iter().cloned().collect();
        for gone in self.budget.sweep(mark, &replaced) {
            self.replaced.remove(&gone);
            if let Some(Item::Done(Ok(image))) = self.items.remove(&gone) {
                cx.drop_image(image, None);
            }
        }
    }
}

#[cfg(test)]
#[path = "images_tests.rs"]
pub(crate) mod tests;
