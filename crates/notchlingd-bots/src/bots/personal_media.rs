use notchling_engine::consent::BotChangeAction;
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use notchling_locale as t;
use notchling_work::bots::personal::media::generate::{ledger_path, GenCaps, GenKind, GenLedger};
use notchling_work::bots::personal::media::given::TurnFiles;
use notchling_work::bots::personal::media::pages::{self, Labels, MakePage, PageError, Pages};
use notchling_work::bots::personal::media::thumbs::{
    self as thumbs, CodePreviewer, Preview, Previewer,
};
use notchling_work::bots::personal::media::{
    Item, Kind, MediaError, MediaStore, Origin, Put, Trust,
};
use notchling_work::bots::personal::taint::RunMarks;
use notchling_work::bots::personal::turns::{Conversation, Turn};
use notchling_work::bots::personal::BotHome;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::given_ops::{noted, with_marks};
use super::PersonalOps;
use crate::bots_ops::{bad, text_of};
use crate::setup_cards::shown;

const ID_USAGE: &str = "takes {\"bot\": text, \"id\": media id, \"organization\": text?}";
const READ_USAGE: &str = "bots.media.read takes {\"bot\": text, \"id\": media id, \"offset\": bytes?, \"length\": bytes (at most 262144), \"organization\": text?}";
const PUT_USAGE: &str = "bots.media.put takes {\"bot\": text, \"path\": absolute file path, \"caption\": text?, \"private\": bool?, \"organization\": text?}";
const PAGE_USAGE: &str = "bots.page.make takes {\"bot\": text, \"title\": text, \"body\": text, \"media\": [media id]?, \"output\": text?, \"organization\": text?}";
const PAGE_REMOVE_USAGE: &str = "bots.page.remove takes {\"bot\": text, \"id\": page id, \"sha256\": text?, \"organization\": text?}";

const THUMB_DEADLINE: Duration = Duration::from_secs(20);
const MEDIA_PER_MESSAGE: usize = 10;

pub(crate) fn preview(kind: Kind, mime: &str, bytes: &[u8]) -> Preview {
    if kind != Kind::Image {
        return CodePreviewer.preview(kind, mime, bytes);
    }
    thumb_child(std::env::current_exe().ok().as_deref())
        .and_then(|exe| preview_in_child(&exe, kind, mime, bytes))
        .unwrap_or_else(Preview::icon)
}

pub(crate) fn thumb_child(exe: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let exe = exe?;
    let own = exe.with_file_name("notchling");
    let meta = std::fs::symlink_metadata(&own).ok()?;
    meta.file_type().is_file().then_some(own)
}

fn preview_in_child(
    exe: &std::path::Path,
    kind: Kind,
    mime: &str,
    bytes: &[u8],
) -> Option<Preview> {
    if bytes.len() as u64 > thumbs::CHILD_MAX_INPUT {
        return None;
    }
    let mut child = limited(&mut Command::new(exe))
        .args([thumbs::CHILD_ARG, kind.as_str(), mime])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let input = bytes.to_vec();
    std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let mut stdout = child.stdout.take()?;
    let (sent, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = (&mut stdout).take(64 * 1024 * 1024).read_to_end(&mut out);
        let _ = sent.send(out);
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < THUMB_DEADLINE => {
                std::thread::sleep(Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let out = answer.recv_timeout(Duration::from_secs(5)).ok()?;
    thumbs::decode_preview(&out)
}

pub fn turn_json(t: &Turn) -> Value {
    let mut v = json!({
        "id": t.id,
        "text": t.text,
        "state": t.state.as_str(),
        "shown": t.shown(),
        "reply": t.visible_reply(),
        "started": t.started,
        "soulVersion": t.soul_version,
    });
    let optional = [
        ("ended", t.ended.map(|e| json!(e))),
        ("reason", t.reason.as_ref().map(|r| json!(r))),
        ("resetAt", t.reset_at.map(|r| json!(r))),
        ("initiator", t.initiator.as_ref().map(|i| json!(i))),
        ("note", t.note.as_ref().map(|n| json!(n))),
        ("brain", t.brain.as_ref().map(|b| json!(b))),
        ("movedFrom", t.moved_from.as_ref().map(|m| json!(m))),
        ("movedUntil", t.moved_until.map(|u| json!(u))),
        ("back", t.back.then_some(json!(true))),
        ("media", (!t.media.is_empty()).then(|| json!(t.media))),
        (
            "signedOut",
            (!t.signed_out.is_empty()).then(|| json!(t.signed_out)),
        ),
    ];
    for (key, value) in optional {
        if let Some(value) = value {
            v[key] = value;
        }
    }
    v
}

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_MEDIA_LIST
        | ops::BOTS_MEDIA_GET
        | ops::BOTS_MEDIA_READ
        | ops::BOTS_MEDIA_THUMB
        | ops::BOTS_PAGES => Some(OpSpec::AGENT_READ),
        ops::BOTS_GENERATORS => Some(OpSpec::AGENT_READ),
        ops::BOTS_MEDIA_PIN
        | ops::BOTS_PAGE_MAKE
        | ops::BOTS_MEDIA_REMOVE
        | ops::BOTS_PAGE_REMOVE
        | ops::BOTS_PAGE_PUBLISH_REQUEST => Some(OpSpec::AGENT_ACTS),
        ops::BOTS_MEDIA_PUT | ops::BOTS_PAGE_PUBLISH => Some(OpSpec::APP),
        _ => super::reach_ops::spec(op),
    }
}

pub(crate) fn media_refused(e: &MediaError) -> ApiError {
    match e {
        MediaError::Io(m) => ApiError::internal(m.clone()),
        _ => bad(e.code()).with_reason(e.code()),
    }
}

fn page_refused(e: &PageError) -> ApiError {
    match e {
        PageError::Media(m) => media_refused(m),
        PageError::Full => bad(&t::bots::assistant_pages_full(
            &pages::MAX_PAGES.to_string(),
        ))
        .with_reason(e.code()),
        PageError::HoldsFull(max) => bad(&t::bots::assistant_pages_hold_full(
            &(max / 1_000_000).to_string(),
        ))
        .with_reason(e.code()),
        PageError::NotFound => bad(PAGE_REMOVE_USAGE).with_reason(e.code()),
        _ => bad(PAGE_USAGE).with_reason(e.code()),
    }
}

pub(crate) fn item_value(i: &Item) -> Value {
    json!({
        "id": i.id,
        "kind": i.kind.as_str(),
        "mime": i.mime,
        "size": i.size,
        "sha256": i.sha256,
        "width": i.width,
        "height": i.height,
        "durationMs": i.duration_ms,
        "thumbId": i.thumb_id(),
        "name": i.name,
        "caption": i.caption,
        "origin": i.origin,
        "trust": i.trust,
        "private": i.private,
        "pinned": i.pinned,
        "created": i.created,
        "aiGenerated": i.ai_generated,
        "provenance": i.provenance,
    })
}

fn owner_only_if_private(caller: &Caller, item: &Item) -> Result<(), ApiError> {
    if item.private && caller.tier != Tier::App {
        return Err(bad(t::bots::assistant_media_private()).with_reason("media_private"));
    }
    Ok(())
}

fn shown_name(item: &Item) -> String {
    if item.name.is_empty() {
        kind_word(item.kind).to_string()
    } else {
        item.name.clone()
    }
}

fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Image => t::bots::assistant_media_kind_image(),
        Kind::Audio => t::bots::assistant_media_kind_audio(),
        Kind::Video => t::bots::assistant_media_kind_video(),
        Kind::File => t::bots::assistant_media_kind_file(),
    }
}

fn b64(bytes: &[u8]) -> String {
    notchling_work::bots::personal::media::to_base64(bytes)
}

pub(crate) const CHILD_CPU_SECONDS: u64 = 15;
pub(crate) const CHILD_MEMORY_BYTES: u64 = 2 << 30;

pub(crate) fn limited(cmd: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let cap = |n: u64| libc::rlimit {
            rlim_cur: n as libc::rlim_t,
            rlim_max: n as libc::rlim_t,
        };
        let cpu = cap(CHILD_CPU_SECONDS);
        let memory = cap(CHILD_MEMORY_BYTES);
        unsafe {
            cmd.pre_exec(move || {
                libc::setrlimit(libc::RLIMIT_CPU, &cpu);
                libc::setrlimit(libc::RLIMIT_DATA, &memory);
                libc::setrlimit(libc::RLIMIT_AS, &memory);
                Ok(())
            });
        }
    }
    cmd
}

pub struct MediaSweep(pub std::sync::Arc<PersonalOps>);

impl crate::bots_loop::Sweep for MediaSweep {
    fn sweep(&self, now_ms: i64) {
        let _ = self.0.media_sweep(now_ms);
        let _ = self.0.reach_sweep(now_ms);
    }
}

static MEDIA_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

thread_local! {
    static MEDIA_HELD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct Unheld;

impl Drop for Unheld {
    fn drop(&mut self) {
        MEDIA_HELD.with(|h| h.set(false));
    }
}

pub(crate) fn with_media_lock<T>(f: impl FnOnce() -> T) -> T {
    if MEDIA_HELD.with(std::cell::Cell::get) {
        return f();
    }
    let _guard = MEDIA_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    MEDIA_HELD.with(|h| h.set(true));
    let _unheld = Unheld;
    f()
}

pub(super) fn turn_files(
    data: &std::path::Path,
    home: &BotHome,
    conv: &std::sync::Mutex<Conversation>,
    turn: &Turn,
) -> Result<TurnFiles, MediaError> {
    with_media_lock(|| {
        let runs = |c: &Conversation| c.running().is_some_and(|t| t.id == turn.id);
        if !conv.lock().is_ok_and(|c| runs(&c)) {
            return Ok(TurnFiles::default());
        }
        let store = MediaStore::for_bot(data, home, None);
        TurnFiles::lay_out(&store, home, (&turn.id, &turn.media))
    })
}

impl PersonalOps {
    pub fn media_sweep(&self, now: i64) -> Vec<String> {
        if !self.switch.is_on() {
            return Vec::new();
        }
        let Ok(all) = notchling_work::bots::personal::list(&self.store, &self.data) else {
            return Vec::new();
        };
        with_media_lock(|| {
            all.bots
                .iter()
                .flat_map(|(home, _)| self.media_of(home).sweep(now).unwrap_or_default())
                .collect()
        })
    }

    pub(super) fn call_media(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        if super::reach_ops::spec(op).is_some() {
            return self.call_reach(caller, op, args);
        }
        with_media_lock(|| self.call_media_locked(caller, op, args))
    }

    fn call_media_locked(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_MEDIA_LIST => self.media_list(caller, args),
            ops::BOTS_MEDIA_GET => self.media_get(caller, args),
            ops::BOTS_MEDIA_READ => self.media_read(caller, args),
            ops::BOTS_MEDIA_THUMB => self.media_thumb(caller, args),
            ops::BOTS_MEDIA_PIN => self.media_pin(caller, args),
            ops::BOTS_MEDIA_PUT => self.media_put(caller, args),
            ops::BOTS_PAGE_MAKE => self.page_make(caller, args),
            ops::BOTS_PAGES => self.pages_list(caller, args),
            ops::BOTS_PAGE_REMOVE => self.page_remove(caller, args),
            ops::BOTS_PAGE_PUBLISH_REQUEST => self.page_publish_request(caller, args),
            ops::BOTS_PAGE_PUBLISH => self.page_publish(caller, args),
            ops::BOTS_MEDIA_REMOVE => self.media_remove(caller, args),
            ops::BOTS_GENERATORS => self.generators(caller, args),
            _ => Err(bad("unknown op")),
        }
    }

    pub(super) fn said_media(
        &self,
        home: &BotHome,
        args: &Value,
    ) -> Result<(Vec<String>, RunMarks), ApiError> {
        let mut marks = RunMarks::default();
        let Some(list) = args.get("media") else {
            return Ok((Vec::new(), marks));
        };
        let ids: Vec<String> = list
            .as_array()
            .ok_or_else(|| bad(t::bots::assistant_media_ids()))?
            .iter()
            .map(|v| v.as_str().map(str::to_string))
            .collect::<Option<_>>()
            .ok_or_else(|| bad(t::bots::assistant_media_ids()))?;
        if ids.len() > MEDIA_PER_MESSAGE {
            return Err(bad(&t::bots::assistant_media_too_many(
                &MEDIA_PER_MESSAGE.to_string(),
            ))
            .with_reason("too_many_media"));
        }
        let store = self.media_of(home);
        for id in &ids {
            let item = store
                .get(id)
                .ok_or_else(|| media_refused(&MediaError::NotFound))?;
            marks = marks.and(item.marks());
        }
        Ok((ids, marks))
    }

    pub(super) fn with_media(
        &self,
        home: &BotHome,
        conv: &std::sync::Mutex<Conversation>,
        turn: Turn,
        media: &[String],
    ) -> Result<Turn, ApiError> {
        if media.is_empty() {
            return Ok(turn);
        }
        let mut c = conv.lock().map_err(|_| ApiError::internal("lock"))?;
        c.set_media(&turn.id, media, home.bot())
            .map_err(|e| ApiError::internal(e.code()))
    }

    fn media_of(&self, home: &BotHome) -> MediaStore {
        MediaStore::for_bot(&self.data, home, None)
    }

    fn media_list(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let kind = match text_of(args, "kind") {
            Some(k) => {
                Some(Kind::parse(k).ok_or_else(|| bad(t::bots::assistant_media_kind_usage()))?)
            }
            None => None,
        };
        let store = self.media_of(&home);
        let items: Vec<Value> = store.list(kind).into_iter().map(item_value).collect();
        let marks = store.list(kind).into_iter().map(|i| i.marks());
        let marks = marks.fold(RunMarks::default(), RunMarks::and);
        let out = json!({
            "bot": home.bot(),
            "items": items,
            "usedBytes": store.used_bytes(),
            "maxBytes": store.max_bytes(),
        });
        Ok(with_marks(caller, out, marks))
    }

    fn item(&self, caller: &Caller, args: &Value) -> Result<(BotHome, MediaStore, Item), ApiError> {
        let (home, _) = self.open(caller, args)?;
        let id = text_of(args, "id").ok_or_else(|| bad(ID_USAGE))?;
        let store = self.media_of(&home);
        let item = store
            .get(id)
            .cloned()
            .ok_or_else(|| media_refused(&MediaError::NotFound))?;
        Ok((home, store, item))
    }

    fn media_get(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (_, _, item) = self.item(caller, args)?;
        let out = json!({"item": item_value(&item)});
        Ok(with_marks(caller, out, item.marks()))
    }

    fn media_read(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (_, store, item) = self.item(caller, args)?;
        owner_only_if_private(caller, &item)?;
        let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
        let length = args
            .get("length")
            .and_then(Value::as_u64)
            .ok_or_else(|| bad(READ_USAGE))?;
        let chunk = store
            .read_chunk(&item.id, offset, length)
            .map_err(|e| media_refused(&e))?;
        let out = json!({
            "id": item.id,
            "offset": chunk.offset,
            "total": chunk.total,
            "sha256": chunk.sha256,
            "eof": chunk.eof,
            "data": b64(&chunk.data),
        });
        Ok(with_marks(caller, out, item.marks()))
    }

    fn media_thumb(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (_, store, item) = self.item(caller, args)?;
        owner_only_if_private(caller, &item)?;
        let size = args
            .get("size")
            .and_then(Value::as_u64)
            .and_then(|s| u32::try_from(s).ok());
        let (size, bytes) = store.thumb(&item.id, size).map_err(|e| media_refused(&e))?;
        let out = json!({"id": item.id, "size": size, "mime": "image/webp", "data": b64(&bytes)});
        Ok(with_marks(caller, out, item.marks()))
    }

    fn media_pin(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, mut store, item) = self.item(caller, args)?;
        let pinned = args.get("pinned").and_then(Value::as_bool).unwrap_or(true);
        if caller.tier != Tier::App {
            self.switch.check()?;
            let apply = json!({"op": ops::BOTS_MEDIA_PIN, "args": {
                "bot": home.bot(), "organization": home.organization(), "id": item.id,
                "pinned": pinned, "sha256": item.sha256}});
            let word = if pinned {
                t::bots::assistant_media_pin()
            } else {
                t::bots::assistant_media_unpin()
            };
            let row = self.card(
                caller,
                args,
                BotChangeAction::MediaPin,
                (home.organization(), home.bot()),
                apply.clone(),
                apply,
                &format!("{word}: {}", shown_name(&item)),
            )?;
            return Ok(json!({"applied": false, "card": shown(self.consent()?, &row)}));
        }
        if text_of(args, "sha256").is_some_and(|sha| sha != item.sha256) {
            return Err(media_refused(&MediaError::NotFound));
        }
        let item = store.pin(&item.id, pinned).map_err(|e| media_refused(&e))?;
        Ok(json!({"item": item_value(&item)}))
    }

    fn media_remove(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, mut store, item) = self.item(caller, args)?;
        if caller.tier != Tier::App {
            self.switch.check()?;
            let apply = json!({"op": ops::BOTS_MEDIA_REMOVE, "args": {
                "bot": home.bot(), "organization": home.organization(), "id": item.id,
                "sha256": item.sha256}});
            let row = self.card(
                caller,
                args,
                BotChangeAction::MediaRemove,
                (home.organization(), home.bot()),
                apply.clone(),
                apply,
                &shown_name(&item),
            )?;
            return Ok(json!({"applied": false, "card": shown(self.consent()?, &row)}));
        }
        if text_of(args, "sha256").is_some_and(|sha| sha != item.sha256) {
            return Err(media_refused(&MediaError::NotFound));
        }
        let gone = store.remove(&item.id).map_err(|e| media_refused(&e))?;
        Ok(json!({"applied": true, "item": item_value(&gone)}))
    }

    fn generators(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let day = notchling_work::bots::personal::journal::day_of((self.now)());
        let caps = GenCaps::default();
        let ledger = GenLedger::open(ledger_path(&self.data, home.organization(), home.bot()));
        let kinds: Vec<Value> = [GenKind::Image, GenKind::Video, GenKind::Speech]
            .into_iter()
            .map(|k| json!({"kind": k.as_str(), "cap": caps.of(k), "used": ledger.used(&day, k)}))
            .collect();
        Ok(json!({"bot": home.bot(), "day": day, "generators": [{
            "name": "muse", "kinds": ["image", "video", "speech"], "connected": false}],
            "caps": kinds}))
    }

    fn media_put(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let path = text_of(args, "path")
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or_else(|| bad(PUT_USAGE))?;
        let meta = std::fs::symlink_metadata(&path).map_err(|_| bad(PUT_USAGE))?;
        if !meta.file_type().is_file() {
            return Err(media_refused(&MediaError::NotRegular));
        }
        if meta.len() > Kind::Video.cap() {
            return Err(media_refused(&MediaError::TooLarge {
                kind: Kind::Video,
                cap: Kind::Video.cap(),
            }));
        }
        let bytes = std::fs::read(&path).map_err(|e| media_refused(&e.into()))?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_string);
        let mut store = self.media_of(&home);
        let mut put = Put::new(&bytes, Origin::Owner, Trust::Owner, (self.now)());
        put.name = name.as_deref();
        put.caption = text_of(args, "caption").unwrap_or("");
        put.private = args.get("private").and_then(Value::as_bool).unwrap_or(true);
        let done = store.put(put).map_err(|e| media_refused(&e))?;
        let preview = preview(done.item.kind, &done.item.mime, &bytes);
        let item = store
            .set_preview(&done.item.id, &preview)
            .unwrap_or(done.item);
        Ok(json!({"item": item_value(&item), "evicted": done.evicted}))
    }

    fn page_remove(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let id = text_of(args, "id").ok_or_else(|| bad(PAGE_REMOVE_USAGE))?;
        let mut pages = Pages::open(pages::pages_dir(
            &self.data,
            home.organization(),
            home.bot(),
        ));
        let row = pages
            .get(id)
            .cloned()
            .ok_or_else(|| page_refused(&PageError::NotFound))?;
        if caller.tier != Tier::App {
            self.switch.check()?;
            let apply = json!({"op": ops::BOTS_PAGE_REMOVE, "args": {
                "bot": home.bot(), "organization": home.organization(), "id": row.id,
                "sha256": row.sha256}});
            let card = self.card(
                caller,
                args,
                BotChangeAction::MediaRemove,
                (home.organization(), home.bot()),
                apply.clone(),
                apply,
                &t::bots::assistant_page_named(&row.title),
            )?;
            return Ok(json!({"applied": false, "card": shown(self.consent()?, &card)}));
        }
        if text_of(args, "sha256").is_some_and(|sha| sha != row.sha256) {
            return Err(page_refused(&PageError::NotFound));
        }
        let mut store = self.media_of(&home);
        let gone = pages
            .remove(&mut store, &row.id)
            .map_err(|e| page_refused(&e))?;
        Ok(json!({"applied": true, "page": gone}))
    }

    fn pages_list(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let pages = Pages::open(pages::pages_dir(
            &self.data,
            home.organization(),
            home.bot(),
        ));
        let marked = |row: &pages::PageRow| {
            let marks = noted(row.marks.as_deref());
            with_marks(caller, json!(row), marks)
        };
        let rows: Vec<Value> = pages.rows().iter().map(marked).collect();
        Ok(json!({"bot": home.bot(), "pages": rows}))
    }

    fn page_make(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let title = text_of(args, "title").ok_or_else(|| bad(PAGE_USAGE))?;
        let body = text_of(args, "body").unwrap_or("");
        let media: Vec<String> = match args.get("media") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(ids)) => ids
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| bad(PAGE_USAGE))
                })
                .collect::<Result<_, _>>()?,
            Some(_) => return Err(bad(PAGE_USAGE)),
        };
        let mut store = self.media_of(&home);
        for id in &media {
            if let Some(item) = store.get(id) {
                owner_only_if_private(caller, item)?;
            }
        }
        let mut pages = Pages::open(pages::pages_dir(
            &self.data,
            home.organization(),
            home.bot(),
        ));
        let soul_title = notchling_work::bots::personal::current_soul(&home)
            .ok()
            .map(|s| s.name)
            .unwrap_or_else(|| home.bot().to_string());
        let labels = Labels {
            ai_generated: t::bots::assistant_media_ai_generated().to_string(),
            made_by: t::bots::assistant_page_made_by(&soul_title),
        };
        let row = pages
            .make(
                &mut store,
                MakePage {
                    title,
                    body,
                    media: &media,
                    source_output: text_of(args, "output"),
                    now: (self.now)(),
                    marks: self.written_with(caller, &home),
                },
                &labels,
            )
            .map_err(|e| page_refused(&e))?;
        let path = pages.html_path(&row.id).map(|p| p.display().to_string());
        Ok(json!({"page": row, "path": path}))
    }
}

#[cfg(all(test, unix))]
#[path = "personal_files_tests.rs"]
mod files_tests;
