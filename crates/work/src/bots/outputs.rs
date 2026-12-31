use std::borrow::Cow;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

use super::outputs_media::{probe, Meta};
use super::outputs_scan::{self as scan, Class};
use super::store::{BotStore, StoreError};

pub const FOLDER: &str = "outputs";
pub const MAX_OUTPUT: usize = scan::LOG_CAP;
pub const ID_PREFIX: &str = "o-";
pub const LIST_MAX: u32 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trust {
    Owner,
    Bot,
    Code,
    Outside,
}

impl Trust {
    pub fn as_str(self) -> &'static str {
        match self {
            Trust::Owner => "owner",
            Trust::Bot => "bot",
            Trust::Code => "code",
            Trust::Outside => "outside",
        }
    }

    pub fn parse(text: &str) -> Option<Trust> {
        match text {
            "owner" => Some(Trust::Owner),
            "bot" => Some(Trust::Bot),
            "code" => Some(Trust::Code),
            "outside" => Some(Trust::Outside),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewOutput<'a> {
    pub kind: &'a str,
    pub mime: &'a str,
    pub run: &'a str,
    pub item: Option<&'a str>,
    pub bot: &'a str,
    pub project: &'a str,
    pub trust: Trust,
    pub created_ms: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Extra<'a> {
    pub trigger: Option<&'a str>,
    pub name: Option<&'a str>,
    pub step: Option<&'a str>,
    pub check_id: Option<&'a str>,
    pub generated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub n: i64,
    pub sha: String,
    pub size: u64,
    pub masked: u32,
    pub cut: bool,
    pub fresh: bool,
}

impl Saved {
    pub fn id(&self) -> String {
        id_of(self.n)
    }
}

pub fn id_of(n: i64) -> String {
    format!("{ID_PREFIX}{n}")
}

pub fn parse_id(text: &str) -> Option<i64> {
    let digits = text.strip_prefix(ID_PREFIX)?;
    if digits.is_empty() || digits.len() > 18 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<i64>().ok().filter(|n| *n > 0)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputRow {
    pub n: i64,
    pub sha: String,
    pub kind: String,
    pub mime: String,
    pub size: u64,
    pub run: String,
    pub item: Option<String>,
    pub bot: String,
    pub project: String,
    pub trust: String,
    pub created_ms: i64,
    pub pinned: bool,
    pub trigger: Option<String>,
    pub keep: String,
    pub masked: u32,
    pub removed_ms: Option<i64>,
    pub place: String,
    pub name: Option<String>,
    pub step: Option<String>,
    pub duration_ms: Option<i64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub preview: Option<String>,
    pub generated: bool,
    pub check_id: Option<String>,
}

impl OutputRow {
    pub fn id(&self) -> String {
        id_of(self.n)
    }

    pub fn removed(&self) -> bool {
        self.removed_ms.is_some()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum OutputError {
    Store(StoreError),
    TooBig,
    Kind,
    NotText,
    Shape,
    Io(String),
    Missing,
}

impl std::fmt::Display for OutputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OutputError::Store(e) => write!(f, "{e}"),
            OutputError::TooBig => write!(f, "output too big"),
            OutputError::Kind => write!(f, "output kind not kept"),
            OutputError::NotText => write!(f, "output is not text"),
            OutputError::Shape => write!(f, "output has the wrong shape"),
            OutputError::Io(e) => write!(f, "{e}"),
            OutputError::Missing => write!(f, "output not found"),
        }
    }
}

impl std::error::Error for OutputError {}

impl From<StoreError> for OutputError {
    fn from(e: StoreError) -> Self {
        OutputError::Store(e)
    }
}

impl From<rusqlite::Error> for OutputError {
    fn from(e: rusqlite::Error) -> Self {
        OutputError::Store(StoreError::Db(e.to_string()))
    }
}

pub fn sha_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn is_sha(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub struct OutputStore {
    dir: PathBuf,
}

struct Prepared<'a> {
    bytes: Cow<'a, [u8]>,
    masked: u32,
    cut: bool,
    class: Class,
    mime: &'static str,
    meta: Meta,
}

fn prepare<'a>(kind: &str, mime: &str, bytes: &'a [u8]) -> Result<Prepared<'a>, OutputError> {
    let class = Class::from_mime(mime).ok_or(OutputError::Kind)?;
    if class.binary() != matches!(kind, scan::IMAGE_KIND | scan::VIDEO_KIND) {
        return Err(OutputError::Kind);
    }
    if class.binary() {
        let expected = if class == Class::Image {
            scan::IMAGE_KIND
        } else {
            scan::VIDEO_KIND
        };
        if kind != expected {
            return Err(OutputError::Kind);
        }
        if bytes.len() > class.cap() {
            return Err(OutputError::TooBig);
        }
        let real = scan::sniff(class, bytes).ok_or(OutputError::Shape)?;
        if real != mime {
            return Err(OutputError::Shape);
        }
        return Ok(Prepared {
            bytes: Cow::Borrowed(bytes),
            masked: 0,
            cut: false,
            class,
            mime: real,
            meta: probe(real, bytes),
        });
    }
    if bytes.len() > scan::MAX_INPUT || (class != Class::Log && bytes.len() > class.cap()) {
        return Err(OutputError::TooBig);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| OutputError::NotText)?;
    let may_be_json = class != Class::Markdown && text.len() <= class.cap();
    let hidden = if may_be_json {
        scan::mask_json(text)
    } else {
        scan::mask_text(text)
    };
    let (masked_text, masked) = hidden.ok_or(OutputError::Shape)?;
    let (final_text, cut) = if class == Class::Log {
        scan::cut_middle(&masked_text, class.cap())
    } else {
        (masked_text, false)
    };
    if final_text.len() > class.cap() {
        return Err(OutputError::TooBig);
    }
    if !scan::shape_ok(kind, &final_text) {
        return Err(OutputError::Shape);
    }
    Ok(Prepared {
        bytes: Cow::Owned(final_text.into_bytes()),
        masked,
        cut,
        class,
        mime: class.mime(),
        meta: Meta::default(),
    })
}

const COLUMNS: &str = "n, sha, kind, mime, size, run, item, bot, project, trust, created_ms, pinned, trigger_id, keep, masked, removed_ms, place, name, step, duration_ms, width, height, preview, COALESCE(generated, 0), check_id";

fn row_of(r: &rusqlite::Row<'_>) -> rusqlite::Result<OutputRow> {
    Ok(OutputRow {
        n: r.get(0)?,
        sha: r.get(1)?,
        kind: r.get(2)?,
        mime: r.get(3)?,
        size: r.get::<_, i64>(4)? as u64,
        run: r.get(5)?,
        item: r.get(6)?,
        bot: r.get(7)?,
        project: r.get(8)?,
        trust: r.get(9)?,
        created_ms: r.get(10)?,
        pinned: r.get(11)?,
        trigger: r.get(12)?,
        keep: r.get(13)?,
        masked: r.get::<_, i64>(14)?.max(0) as u32,
        removed_ms: r.get(15)?,
        place: r.get(16)?,
        name: r.get(17)?,
        step: r.get(18)?,
        duration_ms: r.get(19)?,
        width: r.get::<_, Option<i64>>(20)?.map(|v| v.max(0) as u32),
        height: r.get::<_, Option<i64>>(21)?.map(|v| v.max(0) as u32),
        preview: r.get(22)?,
        generated: r.get::<_, i64>(23)? != 0,
        check_id: r.get(24)?,
    })
}

impl OutputStore {
    pub fn new(data_dir: &Path) -> OutputStore {
        OutputStore {
            dir: data_dir.join("bots").join(FOLDER),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path_of(&self, sha: &str) -> Option<PathBuf> {
        is_sha(sha).then(|| self.dir.join(sha))
    }

    pub fn put(
        &self,
        store: &BotStore,
        new: &NewOutput<'_>,
        bytes: &[u8],
    ) -> Result<String, OutputError> {
        self.save(store, new, &Extra::default(), bytes)
            .map(|saved| saved.sha)
    }

    pub fn save(
        &self,
        store: &BotStore,
        new: &NewOutput<'_>,
        extra: &Extra<'_>,
        bytes: &[u8],
    ) -> Result<Saved, OutputError> {
        let ready = prepare(new.kind, new.mime, bytes)?;
        let sha = sha_of(&ready.bytes);
        let size = ready.bytes.len() as u64;
        let db = store.lock();
        let known: Option<(i64, Option<i64>)> = db
            .query_row(
                "SELECT n, removed_ms FROM bot_outputs
                 WHERE sha = ?1 AND run = ?2 AND kind = ?3 ORDER BY n LIMIT 1",
                params![sha, new.run, new.kind],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let saved = |n: i64, fresh: bool| Saved {
            n,
            sha: sha.clone(),
            size,
            masked: ready.masked,
            cut: ready.cut,
            fresh,
        };
        match known {
            Some((n, None)) => return Ok(saved(n, false)),
            Some((n, Some(_))) => {
                self.write_blob(&sha, &ready.bytes)?;
                db.execute(
                    "UPDATE bot_outputs SET removed_ms = NULL WHERE n = ?1",
                    params![n],
                )?;
                return Ok(saved(n, true));
            }
            None => {}
        }
        self.write_blob(&sha, &ready.bytes)?;
        db.execute(
            "INSERT INTO bot_outputs
                 (sha, kind, mime, size, run, item, bot, project, trust, created_ms, pinned,
                  trigger_id, keep, masked, name, step, duration_ms, width, height, generated,
                  check_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, ?11, ?12, ?13, ?14, ?15,
                     ?16, ?17, ?18, ?19, ?20)",
            params![
                sha,
                new.kind,
                ready.mime,
                size as i64,
                new.run,
                new.item,
                new.bot,
                new.project,
                new.trust.as_str(),
                new.created_ms,
                extra.trigger,
                ready.class.name(),
                ready.masked as i64,
                extra.name,
                extra.step,
                ready.meta.duration_ms,
                ready.meta.width.map(i64::from),
                ready.meta.height.map(i64::from),
                i64::from(extra.generated),
                extra.check_id
            ],
        )?;
        Ok(saved(db.last_insert_rowid(), true))
    }

    fn write_blob(&self, sha: &str, bytes: &[u8]) -> Result<(), OutputError> {
        let io = |e: std::io::Error| OutputError::Io(e.kind().to_string());
        fs::create_dir_all(&self.dir).map_err(io)?;
        let target = self.dir.join(sha);
        if target.is_file() {
            return Ok(());
        }
        let temp = self.dir.join(format!(".{sha}.tmp"));
        let mut file = fs::File::create(&temp).map_err(io)?;
        file.write_all(bytes).map_err(io)?;
        file.sync_all().map_err(io)?;
        drop(file);
        fs::rename(&temp, &target).map_err(io)
    }

    pub fn read(&self, sha: &str) -> Result<Vec<u8>, OutputError> {
        let path = self.path_of(sha).ok_or(OutputError::Missing)?;
        let bytes = fs::read(path).map_err(|_| OutputError::Missing)?;
        if sha_of(&bytes) != sha {
            return Err(OutputError::Missing);
        }
        Ok(bytes)
    }

    pub fn remove(&self, store: &BotStore, n: i64, now: i64) -> Result<bool, OutputError> {
        let db = store.lock();
        self.remove_row(&db, n, now)
    }

    pub(super) fn remove_row(
        &self,
        db: &Connection,
        n: i64,
        now: i64,
    ) -> Result<bool, OutputError> {
        let found: Option<(String, Option<i64>, Option<String>)> = db
            .query_row(
                "SELECT sha, removed_ms, preview FROM bot_outputs WHERE n = ?1",
                params![n],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((sha, removed, preview)) = found else {
            return Err(OutputError::Missing);
        };
        if removed.is_some() {
            return Ok(false);
        }
        db.execute(
            "UPDATE bot_outputs SET removed_ms = ?2 WHERE n = ?1",
            params![n, now],
        )?;
        let others: i64 = db.query_row(
            "SELECT COUNT(*) FROM bot_outputs WHERE sha = ?1 AND removed_ms IS NULL",
            params![sha],
            |r| r.get(0),
        )?;
        if others == 0 {
            if let Some(path) = self.path_of(&sha) {
                let _ = fs::remove_file(path);
            }
        }
        if let Some(child) = preview.as_deref().and_then(parse_id) {
            let pinned: Option<bool> = db
                .query_row(
                    "SELECT pinned FROM bot_outputs WHERE n = ?1 AND generated = 1",
                    params![child],
                    |r| r.get(0),
                )
                .optional()?;
            if pinned == Some(false) {
                self.remove_row(db, child, now)?;
            }
        }
        Ok(true)
    }
}

#[derive(Clone, Debug, Default)]
pub struct OutputQuery {
    pub project: Option<String>,
    pub bot: Option<String>,
    pub item: Option<String>,
    pub run: Option<String>,
    pub kinds: Vec<String>,
    pub pinned: Option<bool>,
    pub before: Option<i64>,
    pub limit: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemFacts {
    pub project: String,
    pub organization: String,
    pub issue: Option<i64>,
}

impl BotStore {
    pub fn outputs_of_run(&self, run: &str) -> Result<Vec<OutputRow>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(&format!(
            "SELECT {COLUMNS} FROM bot_outputs WHERE run = ?1 ORDER BY n"
        ))?;
        let rows = query.query_map(params![run], row_of)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn output(&self, n: i64) -> Result<Option<OutputRow>, StoreError> {
        let db = self.lock();
        Ok(db
            .query_row(
                &format!("SELECT {COLUMNS} FROM bot_outputs WHERE n = ?1"),
                params![n],
                row_of,
            )
            .optional()?)
    }

    pub fn outputs(&self, q: &OutputQuery) -> Result<Vec<OutputRow>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(&format!(
            "SELECT {COLUMNS} FROM bot_outputs
             WHERE (?1 IS NULL OR project = ?1)
               AND (?2 IS NULL OR bot = ?2)
               AND (?3 IS NULL OR item = ?3)
               AND (?4 IS NULL OR run = ?4)
               AND (?5 IS NULL OR pinned = ?5)
               AND (?6 IS NULL OR n < ?6)
             ORDER BY n DESC"
        ))?;
        let rows = query.query_map(
            params![
                q.project,
                q.bot,
                q.item,
                q.run,
                q.pinned.map(i64::from),
                q.before
            ],
            row_of,
        )?;
        let limit = q.limit.clamp(1, LIST_MAX) as usize;
        let mut out = Vec::new();
        for row in rows {
            let row = row?;
            if q.kinds.is_empty() || q.kinds.contains(&row.kind) {
                out.push(row);
                if out.len() >= limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    pub fn count_outputs_of_run(&self, run: &str) -> Result<u32, StoreError> {
        let db = self.lock();
        let n: i64 = db.query_row(
            "SELECT COUNT(*) FROM bot_outputs WHERE run = ?1 AND COALESCE(generated, 0) = 0",
            params![run],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as u32)
    }

    pub fn pinned_bytes(&self, project: &str) -> Result<u64, StoreError> {
        let db = self.lock();
        let n: i64 = db.query_row(
            "SELECT COALESCE(SUM(size), 0) FROM bot_outputs
             WHERE project = ?1 AND pinned = 1 AND removed_ms IS NULL",
            params![project],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as u64)
    }

    pub fn set_output_pinned(&self, n: i64, pinned: bool) -> Result<bool, StoreError> {
        let db = self.lock();
        Ok(db.execute(
            "UPDATE bot_outputs SET pinned = ?2 WHERE n = ?1",
            params![n, i64::from(pinned)],
        )? > 0)
    }

    pub fn set_output_trust(&self, n: i64, trust: Trust) -> Result<bool, StoreError> {
        let db = self.lock();
        Ok(db.execute(
            "UPDATE bot_outputs SET trust = ?2 WHERE n = ?1",
            params![n, trust.as_str()],
        )? > 0)
    }

    pub fn set_item_outputs_trust(
        &self,
        item: &str,
        kinds: &[&str],
        trust: Trust,
    ) -> Result<u32, StoreError> {
        let db = self.lock();
        let mut changed = 0u32;
        for kind in kinds {
            changed += db.execute(
                "UPDATE bot_outputs SET trust = ?3
                 WHERE item = ?1 AND kind = ?2 AND trust != ?3",
                params![item, kind, trust.as_str()],
            )? as u32;
        }
        Ok(changed)
    }

    pub fn set_latest_item_outputs_trust(
        &self,
        item: &str,
        kinds: &[&str],
        trust: Trust,
    ) -> Result<u32, StoreError> {
        let db = self.lock();
        let mut changed = 0u32;
        for kind in kinds {
            changed += db.execute(
                "UPDATE bot_outputs SET trust = ?3
                 WHERE item = ?1 AND kind = ?2 AND trust != ?3
                   AND n = (SELECT MAX(n) FROM bot_outputs WHERE item = ?1 AND kind = ?2)",
                params![item, kind, trust.as_str()],
            )? as u32;
        }
        Ok(changed)
    }

    pub fn output_item_facts(&self, item: &str) -> Result<Option<ItemFacts>, StoreError> {
        let db = self.lock();
        Ok(db
            .query_row(
                "SELECT project, organization, issue FROM work_items WHERE id = ?1",
                params![item],
                |r| {
                    Ok(ItemFacts {
                        project: r.get(0)?,
                        organization: r.get(1)?,
                        issue: r.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn output_run_bot(
        &self,
        run: &str,
    ) -> Result<Option<(String, Option<String>)>, StoreError> {
        let db = self.lock();
        Ok(db
            .query_row(
                "SELECT t.bot, r.trigger_id FROM bot_runs r
                 LEFT JOIN bot_triggers t ON t.id = r.trigger_id WHERE r.id = ?1",
                params![run],
                |r| Ok((r.get::<_, Option<String>>(0)?, r.get(1)?)),
            )
            .optional()?
            .map(|(bot, trigger)| (bot.unwrap_or_default(), trigger)))
    }
}
