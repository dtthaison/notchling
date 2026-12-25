use crate::pictures::{read_regular, Format, Picture, NO_IMAGES};
use crate::sandbox_paths::env_file;
use crate::secrets::Masker;
use crate::tools::read::PAGE_BYTES;
use crate::transcript::Block;
use regex::Regex;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const MAX_FILES: usize = 8;
const TEXT_LIMIT: &str = "50 KiB";
pub(crate) const FILE_TAG: &str = "<file path=";
static MENTIONS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?m)(?:^|[\s(\[{<`'"])@(?:"([^"\n]+)"|([^\s)\]}>\x60'"!?;,]+))"#)
        .unwrap_or_else(|e| unreachable!("{e}"))
});

pub(crate) fn protected(path: &Path) -> bool {
    let path = path
        .to_string_lossy()
        .to_ascii_lowercase()
        .replace('\\', "/");
    let mut parent = "";
    for part in path.split('/') {
        if env_file(part)
            || part.ends_with(".pem")
            || part.starts_with("id_")
            || matches!(
                part,
                ".ssh"
                    | ".aws"
                    | ".gnupg"
                    | "keychains"
                    | ".claude.json"
                    | ".credentials.json"
                    | ".netrc"
                    | ".npmrc"
                    | ".pypirc"
                    | ".git-credentials"
            )
            || matches!(
                (parent, part),
                (".codex", "auth.json")
                    | (".gemini", "oauth_creds.json" | "google_accounts.json")
                    | (".git", "config")
            )
        {
            return true;
        }
        parent = part;
    }
    false
}

fn resolve(
    cwd: &Path,
    private: &[PathBuf],
    denies: &dyn Fn(&Path) -> bool,
    mention: &str,
) -> Result<PathBuf, String> {
    let given = cwd.join(mention);
    let blocked = || format!("Access to {mention} is denied.");
    if protected(&given) || denies(&given) {
        return Err(blocked());
    }
    let path = given
        .canonicalize()
        .map_err(|e| format!("Couldn't read {mention}: {e}."))?;
    if protected(&path) || denies(&path) || private.iter().any(|root| path.starts_with(root)) {
        return Err(blocked());
    }
    if !path.starts_with(cwd) {
        return Err(format!(
            "{mention} is outside the folder this session works in."
        ));
    }
    Ok(path)
}

fn path_words(paragraph: &str) -> Option<Vec<PathBuf>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut chars = paragraph.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                started = true;
                loop {
                    match chars.next()? {
                        '\'' => break,
                        inner => word.push(inner),
                    }
                }
            }
            '\\' => {
                started = true;
                word.push(chars.next()?);
            }
            c if c.is_whitespace() => {
                if std::mem::take(&mut started) {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => {
                started = true;
                word.push(c);
            }
        }
    }
    if started {
        words.push(word);
    }
    words
        .iter()
        .all(|word| word.starts_with('/'))
        .then(|| words.into_iter().map(PathBuf::from).collect())
}

fn chat_attachments(prompt: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for path in prompt.split("\n\n").filter_map(path_words).flatten() {
        if Format::of(&path).is_some() && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

#[cfg(unix)]
fn same_folder(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (a.metadata(), b.metadata()) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => a == b,
    }
}

#[cfg(not(unix))]
fn same_folder(a: &Path, b: &Path) -> bool {
    a == b
}

fn below<'a>(root: &Path, path: &'a Path) -> Option<&'a Path> {
    path.ancestors()
        .find(|dir| same_folder(dir, root))
        .and_then(|dir| path.strip_prefix(dir).ok())
}

fn dropped(rest: &Path) -> bool {
    let parts: Vec<_> = rest.iter().map(|part| part.to_string_lossy()).collect();
    matches!(&parts[..], [drops, stamp, _]
        if drops == "drops" && stamp.bytes().all(|b| b.is_ascii_digit()))
}

fn attached(
    private: &[PathBuf],
    denies: &dyn Fn(&Path) -> bool,
    given: &Path,
) -> Result<PathBuf, String> {
    let shown = plain_name(given);
    let blocked = || format!("Access to {shown} is denied.");
    let path = given
        .canonicalize()
        .map_err(|e| format!("Couldn't read {shown}: {e}."))?;
    let hidden = private
        .iter()
        .filter_map(|root| below(root, &path))
        .any(|rest| !dropped(rest));
    if protected(given) || protected(&path) || hidden || denies(given) || denies(&path) {
        return Err(blocked());
    }
    Ok(path)
}

fn plain_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect()
}

#[derive(Default)]
pub(crate) struct PromptFiles {
    pub(crate) blocks: Vec<Block>,
    pub(crate) images: Vec<Picture>,
}

impl PromptFiles {
    pub(crate) fn read(
        prompt: &str,
        cwd: &Path,
        private: &[PathBuf],
        image_dir: Option<&Path>,
        images: bool,
        (masker, denies): (&Masker, &dyn Fn(&Path) -> bool),
    ) -> Self {
        let mut files = Self::default();
        let Ok(cwd) = cwd.canonicalize() else {
            return files;
        };
        let mut visited = HashSet::new();
        let mut room = PAGE_BYTES;
        for capture in MENTIONS.captures_iter(prompt) {
            let mention = capture.get(1).map_or_else(
                || {
                    capture
                        .get(2)
                        .map_or("", |m| m.as_str().trim_end_matches(['.', ':']))
                },
                |quoted| quoted.as_str(),
            );
            if mention.is_empty() || !visited.insert(mention) {
                continue;
            }
            if visited.len() > MAX_FILES {
                files.note("Only the first 8 file mentions were checked.");
                break;
            }
            match resolve(&cwd, private, denies, mention) {
                Ok(path) => {
                    let format = Format::of(Path::new(mention)).or_else(|| Format::of(&path));
                    let content = match format {
                        Some(_) if !images => Err(NO_IMAGES.into()),
                        Some(format) => Picture::read(&path, format).map(|picture| {
                            if let Some(block) = image_dir.and_then(|dir| picture.save(dir).ok()) {
                                files.blocks.push(block);
                            }
                            files.images.push(picture);
                            format!("Attached image {mention}.")
                        }),
                        None => read_regular(&path, room as u64, TEXT_LIMIT).and_then(|bytes| {
                            room -= bytes.len();
                            let text = std::str::from_utf8(&bytes)
                                .ok()
                                .filter(|s| !s.contains('\0'))
                                .ok_or_else(|| format!("{mention} is not a text file."))?;
                            Ok(format!("{FILE_TAG}{mention:?}>\n{text}\n</file>"))
                        }),
                    };
                    match content {
                        Ok(text) => files.note(&masker.mask(&text)),
                        Err(e) => files.refuse(mention, &e, masker),
                    }
                }
                Err(e) => files.refuse(mention, &e, masker),
            }
        }
        let attachments = chat_attachments(prompt);
        for given in attachments.iter().take(MAX_FILES) {
            let picture = attached(private, denies, given).and_then(|path| {
                let format = Format::of(&path).ok_or("It isn't a picture.")?;
                if !images {
                    return Err(NO_IMAGES.into());
                }
                Picture::read(&path, format)
                    .map_err(|e| e.replace(&path.display().to_string(), "The picture"))
            });
            files.attach(&plain_name(given), picture, image_dir, masker);
        }
        if attachments.len() > MAX_FILES {
            files.note("Only the first 8 attached pictures were read. Tell the user.");
        }
        files
    }

    fn attach(
        &mut self,
        name: &str,
        picture: Result<Picture, String>,
        image_dir: Option<&Path>,
        masker: &Masker,
    ) {
        match picture {
            Ok(picture) => {
                if let Some(block) = image_dir.and_then(|dir| picture.save(dir).ok()) {
                    self.blocks.push(block);
                }
                self.images.push(picture);
                self.note(&masker.mask(&format!(
                    "[The picture {name} is attached to this message, so look at it here. Commands may not be able to open its file. If you need the file itself, ask the user to copy it into the project folder.]"
                )));
            }
            Err(e) => self.refuse(name, &format!("{e} Tell the user."), masker),
        }
    }

    fn refuse(&mut self, path: &str, reason: &str, masker: &Masker) {
        self.note(&masker.mask(&format!("[Couldn't attach {path:?}. {reason}]")));
    }

    fn note(&mut self, text: &str) {
        self.blocks.push(Block::Text { text: text.into() });
    }
}
