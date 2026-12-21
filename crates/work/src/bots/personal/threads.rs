use std::path::PathBuf;

use super::home::{write_atomic, BotHome};

pub const MAX_CHARS: usize = 1500;
pub const HEAD: &str = "## Notes for this conversation";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadError {
    BadChat,
    TooLong,
    Io(String),
}

impl ThreadError {
    pub fn code(&self) -> &'static str {
        match self {
            ThreadError::BadChat => "chat_not_found",
            ThreadError::TooLong => "too_long",
            ThreadError::Io(_) => "io",
        }
    }
}

pub fn dir(home: &BotHome) -> PathBuf {
    home.root().join("memory").join("threads")
}

fn valid(chat: &str) -> bool {
    !chat.is_empty()
        && chat.len() <= 120
        && chat
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub struct Threads {
    dir: PathBuf,
}

impl Threads {
    pub fn new(home: &BotHome) -> Threads {
        Threads { dir: dir(home) }
    }

    fn file(&self, chat: &str) -> Result<PathBuf, ThreadError> {
        if !valid(chat) {
            return Err(ThreadError::BadChat);
        }
        Ok(self.dir.join(format!("{chat}.md")))
    }

    pub fn get(&self, chat: &str) -> String {
        self.file(chat)
            .ok()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default()
    }

    pub fn marks(&self, chat: &str) -> Vec<String> {
        let Ok(path) = self.file(chat) else {
            return Vec::new();
        };
        std::fs::read_to_string(path.with_extension("marks"))
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|m| !m.is_empty())
            .map(str::to_string)
            .collect()
    }

    pub fn set(&self, chat: &str, text: &str) -> Result<String, ThreadError> {
        self.set_marked(chat, text, &[])
    }

    pub fn set_marked(
        &self,
        chat: &str,
        text: &str,
        marks: &[String],
    ) -> Result<String, ThreadError> {
        let path = self.file(chat)?;
        let masked = crate::bots::outputs_scan::mask(text.trim()).0;
        if masked.chars().count() > MAX_CHARS {
            return Err(ThreadError::TooLong);
        }
        if masked.is_empty() {
            self.forget(chat)?;
            return Ok(masked);
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| ThreadError::Io(e.to_string()))?;
        write_atomic(&path, masked.as_bytes()).map_err(|e| ThreadError::Io(e.to_string()))?;
        let mut marks: Vec<String> = marks.to_vec();
        marks.sort();
        marks.dedup();
        let marks_path = path.with_extension("marks");
        if marks.is_empty() {
            let _ = std::fs::remove_file(marks_path);
        } else {
            write_atomic(&marks_path, marks.join("\n").as_bytes())
                .map_err(|e| ThreadError::Io(e.to_string()))?;
        }
        Ok(masked)
    }

    pub fn forget(&self, chat: &str) -> Result<bool, ThreadError> {
        let path = self.file(chat)?;
        let _ = std::fs::remove_file(path.with_extension("marks"));
        match std::fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(ThreadError::Io(e.to_string())),
        }
    }

    pub fn chats(&self) -> Vec<String> {
        let Ok(files) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out: Vec<String> = files
            .flatten()
            .filter_map(|f| {
                let name = f.file_name().to_string_lossy().into_owned();
                name.strip_suffix(".md").map(str::to_string)
            })
            .filter(|c| valid(c))
            .collect();
        out.sort();
        out
    }

    pub fn frame(&self, chat: &str) -> String {
        let text = self.get(chat);
        if text.trim().is_empty() {
            String::new()
        } else {
            let marks = self.marks(chat);
            format!("{HEAD}\n{}\n\n", super::recall::frame_marked(&text, &marks))
        }
    }
}
