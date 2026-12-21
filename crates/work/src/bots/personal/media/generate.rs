use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

use super::store::{MediaStore, Put};
use super::{Item, Kind, MediaError, Origin, Provenance, Trust};
use crate::bots::personal::home::{hex, write_atomic};

pub const PROMPT_MAX_CHARS: usize = 4_000;
pub const VIDEO_DEFAULT_SECONDS: u32 = 8;
pub const SPEECH_CHARS_PER_SECOND: u32 = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GenKind {
    Image,
    Video,
    Speech,
}

impl GenKind {
    pub fn parse(text: &str) -> Option<GenKind> {
        match text {
            "image" => Some(GenKind::Image),
            "video" => Some(GenKind::Video),
            "speech" => Some(GenKind::Speech),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            GenKind::Image => "image",
            GenKind::Video => "video",
            GenKind::Speech => "speech",
        }
    }

    pub fn media_kind(self) -> Kind {
        match self {
            GenKind::Image => Kind::Image,
            GenKind::Video => Kind::Video,
            GenKind::Speech => Kind::Audio,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenCaps {
    pub images: u32,
    pub video_seconds: u32,
    pub speech_seconds: u32,
}

impl Default for GenCaps {
    fn default() -> GenCaps {
        GenCaps {
            images: 20,
            video_seconds: 60,
            speech_seconds: 600,
        }
    }
}

impl GenCaps {
    pub fn of(&self, kind: GenKind) -> u32 {
        match kind {
            GenKind::Image => self.images,
            GenKind::Video => self.video_seconds,
            GenKind::Speech => self.speech_seconds,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenRow {
    pub at: i64,
    pub day: String,
    pub generator: String,
    pub kind: GenKind,
    pub units: u32,
    pub prompt_sha256: String,
    #[serde(default)]
    pub items: Vec<String>,
}

pub struct GenLedger {
    path: PathBuf,
    rows: Vec<GenRow>,
    broken: bool,
}

pub fn ledger_path(data: &Path, organization: &str, bot: &str) -> PathBuf {
    data.join("bots")
        .join("media")
        .join(organization)
        .join(format!("{bot}.generations.json"))
}

impl GenLedger {
    pub fn open(path: PathBuf) -> GenLedger {
        let (rows, broken) = match std::fs::read(&path) {
            Ok(b) => match serde_json::from_slice(&b) {
                Ok(rows) => (rows, false),
                Err(_) => (Vec::new(), true),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), false),
            Err(_) => (Vec::new(), true),
        };
        GenLedger { path, rows, broken }
    }

    pub fn broken(&self) -> bool {
        self.broken
    }

    pub fn rows(&self) -> &[GenRow] {
        &self.rows
    }

    pub fn used(&self, day: &str, kind: GenKind) -> u32 {
        if self.broken {
            return u32::MAX;
        }
        self.rows
            .iter()
            .filter(|r| r.day == day && r.kind == kind)
            .fold(0u32, |n, r| n.saturating_add(r.units))
    }

    fn fill_last(&mut self, items: Vec<String>) {
        if let Some(last) = self.rows.last_mut() {
            last.items = items;
        }
        let _ = self.save();
    }

    fn save(&self) -> Result<(), MediaError> {
        let bytes = serde_json::to_vec(&self.rows).map_err(|e| MediaError::Io(e.to_string()))?;
        write_atomic(&self.path, &bytes)?;
        Ok(())
    }

    fn record(&mut self, row: GenRow) -> Result<(), MediaError> {
        if self.broken {
            return Err(MediaError::Corrupt);
        }
        self.rows.push(row);
        let keep = self.rows.len().saturating_sub(1_000);
        self.rows.drain(..keep);
        let bytes = serde_json::to_vec(&self.rows).map_err(|e| MediaError::Io(e.to_string()))?;
        write_atomic(&self.path, &bytes)?;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GenError {
    EmptyPrompt,
    PromptTooLong,
    NoGenerator,
    RefNotFound(String),
    RefNotImage(String),
    RefsNotGranted,
    WrongKind,
    Nothing,
    Generator(String),
    Media(MediaError),
}

impl GenError {
    pub fn code(&self) -> &'static str {
        match self {
            GenError::EmptyPrompt => "generate_empty_prompt",
            GenError::PromptTooLong => "generate_prompt_too_long",
            GenError::NoGenerator => "generator_unavailable",
            GenError::RefNotFound(_) => "media_not_found",
            GenError::RefNotImage(_) => "generate_reference_not_image",
            GenError::RefsNotGranted => "generate_references_not_granted",
            GenError::WrongKind => "generate_wrong_kind",
            GenError::Nothing => "generate_nothing_made",
            GenError::Generator(_) => "generator_failed",
            GenError::Media(e) => e.code(),
        }
    }
}

impl From<MediaError> for GenError {
    fn from(e: MediaError) -> GenError {
        GenError::Media(e)
    }
}

impl From<std::io::Error> for GenError {
    fn from(e: std::io::Error) -> GenError {
        GenError::Media(e.into())
    }
}

pub struct GenJob {
    pub kind: GenKind,
    pub prompt: String,
    pub references: Vec<PathBuf>,
    pub seconds: Option<u32>,
}

pub trait Generator {
    fn name(&self) -> &str;
    fn makes(&self, kind: GenKind) -> bool;
    fn has_room(&self) -> bool {
        true
    }
    fn model(&self) -> Option<String> {
        None
    }
    fn generate(&self, job: &GenJob, scratch: &Path) -> Result<Vec<PathBuf>, GenError>;
}

pub trait MuseClient {
    fn image(
        &self,
        prompt: &str,
        references: &[PathBuf],
        out: &Path,
    ) -> Result<Vec<PathBuf>, String>;
    fn video(
        &self,
        prompt: &str,
        references: &[PathBuf],
        seconds: u32,
        out: &Path,
    ) -> Result<Vec<PathBuf>, String>;
    fn speech(&self, text: &str, out: &Path) -> Result<Vec<PathBuf>, String>;
    fn has_room(&self) -> bool {
        true
    }
}

pub struct Muse<C: MuseClient> {
    pub client: C,
    pub model: Option<String>,
}

impl<C: MuseClient> Generator for Muse<C> {
    fn name(&self) -> &str {
        "muse"
    }

    fn makes(&self, _kind: GenKind) -> bool {
        true
    }

    fn has_room(&self) -> bool {
        self.client.has_room()
    }

    fn model(&self) -> Option<String> {
        self.model.clone()
    }

    fn generate(&self, job: &GenJob, scratch: &Path) -> Result<Vec<PathBuf>, GenError> {
        match job.kind {
            GenKind::Image => self.client.image(&job.prompt, &job.references, scratch),
            GenKind::Video => self.client.video(
                &job.prompt,
                &job.references,
                job.seconds.unwrap_or(VIDEO_DEFAULT_SECONDS),
                scratch,
            ),
            GenKind::Speech => self.client.speech(&job.prompt, scratch),
        }
        .map_err(GenError::Generator)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenRequest {
    pub kind: GenKind,
    pub prompt: String,
    pub references: Vec<String>,
    pub seconds: Option<u32>,
}

pub struct GenContext<'a> {
    pub day: &'a str,
    pub now: i64,
    pub tainted: bool,
    pub private_run: bool,
    pub refs_granted: &'a [String],
    pub approved: bool,
    pub run: Option<String>,
    pub trigger: Option<String>,
    pub prompt_output: Option<String>,
    pub scratch: &'a Path,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardReason {
    OverCap {
        kind: GenKind,
        used: u32,
        cap: u32,
        asked: u32,
    },
    PrivateReference(String),
    ReceivedReference(String),
    TaintedPrivate,
}

impl CardReason {
    pub fn code(&self) -> &'static str {
        match self {
            CardReason::OverCap { .. } => "generate_over_cap",
            CardReason::PrivateReference(_) => "generate_private_reference",
            CardReason::ReceivedReference(_) => "generate_received_reference",
            CardReason::TaintedPrivate => "generate_tainted_private",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Made {
        generator: String,
        items: Vec<Item>,
    },
    Card {
        generator: String,
        reasons: Vec<CardReason>,
    },
}

pub fn units(req: &GenRequest) -> u32 {
    match req.kind {
        GenKind::Image => 1,
        GenKind::Video => req.seconds.unwrap_or(VIDEO_DEFAULT_SECONDS).max(1),
        GenKind::Speech => (req.prompt.chars().count() as u32)
            .div_ceil(SPEECH_CHARS_PER_SECOND)
            .max(1),
    }
}

pub fn pick<'g>(gens: &'g [&'g dyn Generator], kind: GenKind) -> Option<&'g dyn Generator> {
    gens.iter().copied().find(|g| g.makes(kind) && g.has_room())
}

pub fn gate(
    store: &MediaStore,
    ledger: &GenLedger,
    caps: &GenCaps,
    generator: &str,
    req: &GenRequest,
    ctx: &GenContext<'_>,
) -> Result<Vec<CardReason>, GenError> {
    let prompt = req.prompt.trim();
    if prompt.is_empty() {
        return Err(GenError::EmptyPrompt);
    }
    if prompt.chars().count() > PROMPT_MAX_CHARS {
        return Err(GenError::PromptTooLong);
    }
    let mut reasons = Vec::new();
    for id in &req.references {
        let item = store
            .get(id)
            .ok_or_else(|| GenError::RefNotFound(id.clone()))?;
        if item.kind != Kind::Image {
            return Err(GenError::RefNotImage(id.clone()));
        }
        if !ctx.refs_granted.iter().any(|g| g == generator) {
            return Err(GenError::RefsNotGranted);
        }
        if item.private {
            reasons.push(CardReason::PrivateReference(id.clone()));
        } else if item.origin == Origin::Received || item.trust == Trust::Outside {
            reasons.push(CardReason::ReceivedReference(id.clone()));
        }
    }
    let used = ledger.used(ctx.day, req.kind);
    let cap = caps.of(req.kind);
    let asked = units(req);
    if used.saturating_add(asked) > cap {
        reasons.insert(
            0,
            CardReason::OverCap {
                kind: req.kind,
                used,
                cap,
                asked,
            },
        );
    }
    if ctx.tainted && ctx.private_run {
        reasons.push(CardReason::TaintedPrivate);
    }
    Ok(reasons)
}

pub fn generate(
    store: &mut MediaStore,
    ledger: &mut GenLedger,
    gens: &[&dyn Generator],
    caps: &GenCaps,
    req: &GenRequest,
    ctx: &GenContext<'_>,
) -> Result<Outcome, GenError> {
    let generator = pick(gens, req.kind).ok_or(GenError::NoGenerator)?;
    let reasons = gate(store, ledger, caps, generator.name(), req, ctx)?;
    if !reasons.is_empty() && !ctx.approved {
        return Ok(Outcome::Card {
            generator: generator.name().to_string(),
            reasons,
        });
    }
    let scratch = ctx
        .scratch
        .join(format!("gen-{}-{}", ctx.now, ledger.rows.len()));
    ledger.record(GenRow {
        at: ctx.now,
        day: ctx.day.to_string(),
        generator: generator.name().to_string(),
        kind: req.kind,
        units: units(req),
        prompt_sha256: prompt_sha(&req.prompt),
        items: Vec::new(),
    })?;
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch)?;
    let made = run_in(store, generator, req, ctx, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    let items = made?;
    ledger.fill_last(items.iter().map(|i| i.id.clone()).collect());
    Ok(Outcome::Made {
        generator: generator.name().to_string(),
        items,
    })
}

pub fn prompt_sha(prompt: &str) -> String {
    hex(&Sha256::digest(prompt.trim().as_bytes()))
}

fn run_in(
    store: &mut MediaStore,
    generator: &dyn Generator,
    req: &GenRequest,
    ctx: &GenContext<'_>,
    scratch: &Path,
) -> Result<Vec<Item>, GenError> {
    let refs_dir = scratch.join("refs");
    let out_dir = scratch.join("out");
    std::fs::create_dir_all(&refs_dir)?;
    std::fs::create_dir_all(&out_dir)?;
    let mut references = Vec::new();
    for (n, id) in req.references.iter().enumerate() {
        let bytes = store.read(id)?;
        let ext = store
            .get(id)
            .and_then(|i| i.mime.strip_prefix("image/").map(str::to_string))
            .unwrap_or_else(|| "bin".to_string());
        let path = refs_dir.join(format!("ref-{n}.{ext}"));
        std::fs::write(&path, bytes)?;
        references.push(path);
    }
    let job = GenJob {
        kind: req.kind,
        prompt: req.prompt.trim().to_string(),
        references,
        seconds: req.seconds,
    };
    let files = generator.generate(&job, &out_dir)?;
    let want = req.kind.media_kind();
    let refs_private = req
        .references
        .iter()
        .any(|id| store.get(id).is_some_and(|i| i.private));
    let mut items = Vec::new();
    let root = std::fs::canonicalize(&out_dir)?;
    for file in files {
        let meta = std::fs::symlink_metadata(&file).map_err(|_| GenError::Nothing)?;
        if !meta.file_type().is_file() {
            return Err(MediaError::NotRegular.into());
        }
        let real = std::fs::canonicalize(&file)?;
        if !real.starts_with(&root) {
            return Err(MediaError::NotRegular.into());
        }
        if meta.len() > want.cap() {
            return Err(MediaError::TooLarge {
                kind: want,
                cap: want.cap(),
            }
            .into());
        }
        let bytes = std::fs::read(&real)?;
        let name = real
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string);
        let mut put = Put::new(&bytes, Origin::Made, Trust::Bot, ctx.now);
        put.name = name.as_deref();
        put.ai_generated = true;
        put.private = ctx.private_run || refs_private;
        put.provenance = Provenance {
            run: ctx.run.clone(),
            trigger: ctx.trigger.clone(),
            tool: Some("media.generate".to_string()),
            generator: Some(generator.name().to_string()),
            model: generator.model(),
            prompt_output: ctx.prompt_output.clone(),
            prompt_sha256: Some(prompt_sha(&req.prompt)),
            parents: req.references.clone(),
        };
        let found = super::sniff::sniff(&bytes, put.name, None).map_err(MediaError::from)?;
        if found.kind != want {
            return Err(GenError::WrongKind);
        }
        items.push(store.put(put)?.item);
    }
    if items.is_empty() {
        return Err(GenError::Nothing);
    }
    Ok(items)
}
