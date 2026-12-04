use crate::pictures::{read_regular, Format, Picture, NO_IMAGES};
use crate::secrets::Masker;
use crate::tools::read::PAGE_BYTES;
use crate::transcript::Block;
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
        files
    }

    fn refuse(&mut self, path: &str, reason: &str, masker: &Masker) {
        self.note(&masker.mask(&format!("[Couldn't attach {path:?}. {reason}]")));
    }

    fn note(&mut self, text: &str) {
        self.blocks.push(Block::Text { text: text.into() });
    }
}
