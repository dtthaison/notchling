use crate::instructions::{resolve_inside, Instructions, CAP};
use crate::prompt_files::protected;
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

const MAX_DEPTH: u8 = 5;
const CUT: &str = "\n[Instructions cut at 32 KB.]\n";

pub(crate) struct Loader<'a> {
    denies: &'a dyn Fn(&Path) -> bool,
    found: Instructions,
    seen: HashSet<PathBuf>,
}

impl<'a> Loader<'a> {
    pub(crate) fn new(denies: &'a dyn Fn(&Path) -> bool) -> Loader<'a> {
        Loader {
            denies,
            found: Instructions::default(),
            seen: HashSet::new(),
        }
    }

    pub(crate) fn add(&mut self, path: &Path, boundary: &Path, label: &str) {
        self.file(path, boundary, Some(label), 0);
    }

    pub(crate) fn finish(mut self) -> Instructions {
        if self.found.truncated {
            let text = &mut self.found.text;
            text.truncate(text.floor_char_boundary(text.len().min(CAP - CUT.len())));
            text.push_str(CUT);
        }
        self.found
    }

    fn push(&mut self, text: &str) {
        let room = CAP - self.found.text.len();
        self.found.truncated |= text.len() > room;
        self.found
            .text
            .push_str(&text[..text.floor_char_boundary(room.min(text.len()))]);
    }

    fn file(&mut self, path: &Path, boundary: &Path, label: Option<&str>, depth: u8) {
        if self.found.truncated {
            return;
        }
        let Some(real) = resolve_inside(path, boundary) else {
            return;
        };
        let hidden = |path: &Path| protected(path) || (self.denies)(path);
        if (depth > 0 && (hidden(path) || hidden(&real))) || !self.seen.insert(real.clone()) {
            return;
        }
        let mut bytes = Vec::new();
        if File::open(&real)
            .and_then(|f| f.take(CAP as u64 + 1).read_to_end(&mut bytes))
            .is_err()
        {
            return;
        }
        let cut = bytes.len() > CAP;
        let bytes = &bytes[..bytes.len().min(CAP)];
        let body = match std::str::from_utf8(bytes) {
            Ok(text) => text,
            Err(e) if cut && e.error_len().is_none() => {
                let Ok(text) = std::str::from_utf8(&bytes[..e.valid_up_to()]) else {
                    return;
                };
                text
            }
            Err(_) => return,
        };
        if body.trim().is_empty() && !cut {
            return;
        }
        self.found.files.push(path.to_path_buf());
        if let Some(label) = label {
            self.push(&format!("## {label}\n"));
        }
        for line in body.trim().lines() {
            if self.found.truncated {
                break;
            }
            if let Some(relative) = line.trim().strip_prefix('@').filter(|p| !p.is_empty()) {
                let relative = Path::new(relative);
                if depth < MAX_DEPTH && relative.is_relative() {
                    if let Some(dir) = path.parent() {
                        self.file(&dir.join(relative), boundary, None, depth + 1);
                    }
                }
            } else {
                self.push(line);
                self.push("\n");
            }
        }
        if label.is_some() {
            self.push("\n");
        }
        self.found.truncated |= cut;
    }
}
