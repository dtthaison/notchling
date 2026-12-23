use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    img, App, AppContext, Asset, Context, Entity, EntityId, ImageCacheError, ImageSource, Img,
    ImgResourceLoader, ObjectFit, RenderImage, Resource, StyledImage, Task, Window,
};
use image::Frame;

use crate::chat::image_budget::{Budget, BYTES, COUNT};
use crate::chat::image_fit::{self, FileStamp, Fit, Room};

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

    fn path(&self) -> Option<&Path> {
        match self {
            Origin::File(stamp) => Some(&stamp.path),
            Origin::Memory { of, .. } => of.as_deref(),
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
    sweeping: Option<Task<()>>,
}

thread_local! {
    static SHARED: RefCell<Option<Entity<BoundedImages>>> = const { RefCell::new(None) };
}

pub fn install(cx: &mut App) {
    let cache = cx.new(|_| BoundedImages {
        items: HashMap::new(),
        budget: Budget::new(BYTES, COUNT),
        replaced: HashSet::new(),
        sweeping: None,
    });
    SHARED.with(|shared| *shared.borrow_mut() = Some(cache));
}

pub fn file(path: &Path, width: f32, height: f32, fit: Fit) -> Img {
    let origin = Origin::File(image_fit::stamp_of(path));
    shown(origin, Data::File(path.to_path_buf()), (width, height), fit)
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
    shown(origin, Data::Memory(image.clone()), (width, height), fit)
}

fn shown(origin: Origin, data: Data, (width, height): (f32, f32), fit: Fit) -> Img {
    let object_fit = match fit {
        Fit::Cover => ObjectFit::Cover,
        Fit::Contain => ObjectFit::Contain,
    };
    let Some(cache) = SHARED.with(|shared| shared.borrow().clone()) else {
        return match data {
            Data::File(path) => img(path),
            Data::Memory(image) => img(image),
        }
        .object_fit(object_fit);
    };
    let load = move |window: &mut Window, cx: &mut App| {
        let room = Room::new(width, height, window.scale_factor(), fit);
        let key = (origin.clone(), room);
        cache.update(cx, |cache, cx| cache.load(key, &data, window, cx))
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

async fn produce(
    data: Data,
    room: Room,
    vector: Option<impl std::future::Future<Output = Shown>>,
    unnamed: impl FnOnce(Vec<u8>) -> Shown,
) -> Shown {
    let read;
    let bytes: &[u8] = match &data {
        Data::File(path) => {
            read = image_fit::read(path).map_err(failed)?;
            &read
        }
        Data::Memory(image) => &image.bytes,
    };
    match image_fit::raster(bytes) {
        Some(format) => image_fit::decode(bytes, format, room)
            .map(|pixels| Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
            .map_err(failed),
        None => match vector {
            Some(vector) => vector.await,
            None => unnamed(bytes.to_vec()),
        },
    }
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
        let vector = key.0.path().map(|path| {
            let resource = Resource::Path(path.into());
            ImgResourceLoader::load(resource, cx)
        });
        let svg = cx.svg_renderer();
        let unnamed = move |bytes| {
            gpui::Image::from_bytes(gpui::ImageFormat::Svg, bytes)
                .to_image_data(svg)
                .map_err(|e| failed(e.to_string()))
        };
        let task = cx.spawn(async move |this, cx| {
            let decoded = cx
                .background_executor()
                .spawn(produce(data, room, vector, unnamed))
                .await;
            this.update(cx, |cache, cx| cache.finished(key, decoded, cx))
                .ok();
        });
        Item::Loading {
            waiting: HashSet::from([view]),
            _task: task,
        }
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
        if self.sweeping.is_none() && (self.budget.over() || !self.replaced.is_empty()) {
            self.sweep_after_a_full_redraw(cx);
        }
    }

    fn sweep_after_a_full_redraw(&mut self, cx: &mut Context<Self>) {
        let mark = self.budget.mark();
        cx.refresh_windows();
        self.sweeping = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REDRAWN).await;
            this.update(cx, |cache, cx| cache.sweep(mark, cx)).ok();
        }));
    }

    fn sweep(&mut self, mark: u64, cx: &mut Context<Self>) {
        self.sweeping = None;
        let replaced: Vec<Key> = self.replaced.iter().cloned().collect();
        for gone in self.budget.sweep(mark, &replaced) {
            self.replaced.remove(&gone);
            if let Some(Item::Done(Ok(image))) = self.items.remove(&gone) {
                cx.drop_image(image, None);
            }
        }
    }
}
