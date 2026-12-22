use crate::pictures::{read_regular, Format, Picture, NO_IMAGES};
use crate::secrets::Masker;
use crate::tools::read::PAGE_BYTES;
use crate::transcript::Block;
use notchling_engine::transcript::message::image_spans;
use regex::Regex;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const MAX_FILES: usize = 8;
const TEXT_LIMIT: &str = "50 KiB";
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
        if part.starts_with(".env")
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

fn resolve(cwd: &Path, private: &[PathBuf], mention: &str) -> Result<PathBuf, String> {
    let given = cwd.join(mention);
    let blocked = || format!("Access to {mention} is denied.");
    if protected(&given) {
        return Err(blocked());
    }
    let path = given
        .canonicalize()
        .map_err(|e| format!("Couldn't read {mention}: {e}."))?;
    if protected(&path) || private.iter().any(|root| path.starts_with(root)) {
        return Err(blocked());
    }
    if !path.starts_with(cwd) {
        return Err(format!(
            "{mention} is outside the folder this session works in."
        ));
    }
    Ok(path)
}

fn chat_attachments(prompt: &str) -> Vec<PathBuf> {
    let tail = prompt.trim_end().rsplit("\n\n").next().unwrap_or("").trim();
    if !tail.starts_with('/') && !tail.starts_with("'/") {
        return Vec::new();
    }
    let mut out: Vec<PathBuf> = Vec::new();
    for (_, path) in image_spans(tail) {
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

fn dropped(root: &Path, path: &Path) -> bool {
    let Ok(rest) = path.strip_prefix(root.join("drops")) else {
        return false;
    };
    let parts: Vec<_> = rest.iter().map(|part| part.to_string_lossy()).collect();
    matches!(&parts[..], [stamp, _] if stamp.bytes().all(|b| b.is_ascii_digit()))
}

fn attached(private: &[PathBuf], given: &Path) -> Result<PathBuf, String> {
    let shown = plain_name(given);
    let blocked = || format!("Access to {shown} is denied.");
    let path = given
        .canonicalize()
        .map_err(|e| format!("Couldn't read {shown}: {e}."))?;
    let hidden = private
        .iter()
        .any(|root| path.starts_with(root) && !dropped(root, &path));
    if protected(given) || protected(&path) || hidden {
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
        masker: &Masker,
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
            match resolve(&cwd, private, mention) {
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
                            Ok(format!("<file path={mention:?}>\n{text}\n</file>"))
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
        for given in chat_attachments(prompt).iter().take(MAX_FILES) {
            files.attach(given, private, image_dir, images, masker);
        }
        files
    }

    fn attach(
        &mut self,
        given: &Path,
        private: &[PathBuf],
        image_dir: Option<&Path>,
        images: bool,
        masker: &Masker,
    ) {
        let name = plain_name(given);
        let picture = attached(private, given).and_then(|path| {
            let format = Format::of(&path).ok_or("It isn't a PNG, JPEG, GIF or WebP picture.")?;
            if images {
                Picture::read(&path, format)
            } else {
                Err(format!("{NO_IMAGES} Tell the user."))
            }
        });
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
            Err(e) => self.refuse(&name, &e, masker),
        }
    }

    fn refuse(&mut self, path: &str, reason: &str, masker: &Masker) {
        self.note(&masker.mask(&format!("[Couldn't attach {path:?}. {reason}]")));
    }

    fn note(&mut self, text: &str) {
        self.blocks.push(Block::Text { text: text.into() });
    }
}
