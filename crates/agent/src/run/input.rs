use super::shell::SHELL_OUTPUT;
use super::{joined, Session};
use crate::model_options::{supports_images, Effort};
use crate::pictures::{attachment_dir, Picture};
use crate::prompt_files::{PromptFiles, FILE_TAG};
use crate::provider::{Message, Role};
use crate::tool_profile::ToolProfile;
use crate::tools::spill::spilled;
use crate::transcript::Block;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const SPILL_READ_MAX: u64 = 16 * 1024 * 1024;

pub(super) struct Input {
    pub(super) effort: Option<Effort>,
    pub(super) profile: ToolProfile,
    pub(super) images: bool,
    pub(super) images_set: Option<bool>,
    pub(super) skills: bool,
    pub(super) isolated: bool,
    pub(super) skill_roots: Vec<PathBuf>,
    home: Option<PathBuf>,
    private: Vec<PathBuf>,
}

impl Input {
    pub(super) fn new(model: &str) -> Self {
        Self {
            effort: None,
            profile: ToolProfile::Full,
            images: supports_images(model),
            images_set: None,
            skills: false,
            isolated: false,
            skill_roots: Vec::new(),
            home: None,
            private: Vec::new(),
        }
    }
}

impl<'a> Session<'a> {
    pub(crate) fn with_input(
        mut self,
        effort: Option<Effort>,
        profile: ToolProfile,
        images: Option<bool>,
        home: &Path,
        default_home: &Path,
    ) -> Self {
        self.input.effort = effort;
        self.input.profile = profile;
        self.input.images_set = images;
        self.input.images = images.unwrap_or(self.input.images);
        self.input.home = home.canonicalize().ok();
        let data = if default_home.file_name().is_some_and(|name| name == "agent") {
            default_home.parent().unwrap_or(default_home)
        } else {
            default_home
        };
        self.input.private = [data, home]
            .into_iter()
            .filter_map(|p| p.canonicalize().ok())
            .collect();
        self
    }

    pub(crate) fn with_skills(mut self, skills: &[crate::skills::Skill]) -> Self {
        self.input.skills = !skills.is_empty();
        self.input.skill_roots = skills.iter().map(|s| s.dir.clone()).collect();
        self
    }

    fn attachment_dir(&self) -> Option<PathBuf> {
        attachment_dir(self.input.home.as_deref()?, &self.id)
    }

    pub fn with_isolated(mut self, isolated: bool) -> Self {
        self.input.isolated = isolated;
        self
    }

    pub(super) fn prompt_files(&self, prompt: &str) -> PromptFiles {
        if self.input.isolated {
            return PromptFiles::default();
        }
        PromptFiles::read(
            prompt,
            &self.cwd,
            &self.input.private,
            self.attachment_dir().as_deref(),
            self.input.images,
            (&self.masker, &|path| {
                self.permissions.denies_read(path, &self.masker)
            }),
        )
    }

    pub(super) fn observe_attached(&mut self, blocks: &[Block]) {
        for block in blocks {
            let Block::Text { text } = block else {
                continue;
            };
            if text.starts_with(SHELL_OUTPUT) {
                for path in spilled(text) {
                    if let Some(full) = self.spilled_text(path) {
                        self.permissions.observe_local(&full);
                    }
                }
            }
            if text.starts_with(SHELL_OUTPUT) || text.starts_with(FILE_TAG) {
                self.permissions.observe_local(text);
            }
        }
    }

    pub(super) fn spilled_text(&self, path: &str) -> Option<String> {
        let path = Path::new(path);
        let climbs = path.components().any(|part| part == Component::ParentDir);
        if climbs || !path.starts_with(self.spill_dir()) {
            return None;
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(SPILL_READ_MAX).read_to_end(&mut bytes))
            .ok()?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub(super) fn user_message(text: &str, attachments: &[Block]) -> Message {
        let joined = joined(attachments);
        let text = if joined.is_empty() {
            text.into()
        } else {
            format!("{text}\n\n{joined}")
        };
        Message::new(Role::User, &text)
    }

    pub(super) fn saved_picture(&self, picture: &Picture) -> Option<Block> {
        picture.save(&self.attachment_dir()?).ok()
    }

    pub(super) fn restore_pictures(&self, blocks: &[Block]) -> Vec<Picture> {
        if !self.input.images {
            return Vec::new();
        }
        let Some(dir) = self.attachment_dir() else {
            return Vec::new();
        };
        blocks
            .iter()
            .filter_map(|b| match b {
                Block::Image { path, hash } => Picture::restore(&dir, Path::new(path), hash),
                _ => None,
            })
            .collect()
    }
}
