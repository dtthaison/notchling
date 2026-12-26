use crate::permission::Mode;
use crate::sandbox_paths::{sensitive, target, Sandbox, DENIED_PATH};
use crate::tools::{edit_grant, flag_of, text_of, Class, Tool, ToolContext, ONCE};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub(crate) enum Access {
    Standard,
    Read { outside: bool, sensitive: bool },
    Edit { outside: bool },
    Shell { sandboxed: bool },
    Networked,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gate {
    Allow,
    Ask,
    AskOnce,
    DenyPlan,
    DenyPath,
}

impl Access {
    pub fn gate(&self, mode: Mode, class: Class) -> Gate {
        use Gate::*;
        let mode = mode.bounds();
        match self {
            Access::Blocked => DenyPath,
            Access::Shell { sandboxed: false } | Access::Edit { outside: true } => {
                if mode == Mode::Plan {
                    DenyPlan
                } else {
                    AskOnce
                }
            }
            Access::Networked if mode == Mode::Plan => DenyPlan,
            Access::Shell { sandboxed: true } if mode == Mode::Full => Allow,
            Access::Shell { sandboxed: true } | Access::Networked => Ask,
            Access::Read { outside, sensitive }
                if (*outside || *sensitive) && mode != Mode::Full =>
            {
                AskOnce
            }
            Access::Read { .. } => Allow,
            _ => match (mode, class) {
                (_, Class::Read | Class::Free) => Allow,
                (Mode::Full, Class::WebFetch | Class::Mcp | Class::McpRead) => Allow,
                (_, Class::WebFetch | Class::McpRead) => Ask,
                (Mode::Plan, Class::Mcp) => DenyPlan,
                (_, Class::Mcp) => Ask,
                (Mode::Plan, Class::Edit | Class::Shell) => DenyPlan,
                (Mode::Edits | Mode::Full, Class::Edit) => Allow,
                _ => Ask,
            },
        }
    }
}

impl Access {
    pub fn sandboxed(&self) -> bool {
        matches!(self, Access::Shell { sandboxed: true } | Access::Networked)
    }

    pub fn reach(&self, class: Class, offline: bool) -> &'static str {
        match (self, class) {
            (Access::Networked, _) => {
                "in a sandbox with the network on for this call: only the files the command itself writes are limited, to the project and temporary folders. It can read the user's other files, send data out and accept connections. Servers on this computer and the local network work outside the sandbox, so a request to one can change things anywhere"
            }
            (Access::Shell { sandboxed: true }, _) if offline => {
                "in a sandbox without a network: it can change only the project and temporary folders"
            }
            (Access::Shell { sandboxed: true }, _) => {
                "in a sandbox with the network on: only the files the command itself writes are limited, to the project and temporary folders. It can read the user's other files, send data out and accept connections. Servers on this computer and the local network work outside the sandbox, so a request to one can change things anywhere"
            }
            (Access::Shell { sandboxed: false }, _) => {
                "outside the sandbox, with all the rights and logins of the user"
            }
            (Access::Edit { outside: false }, _) => "on a file in the project",
            (Access::Edit { outside: true }, _) => "on a file outside the project",
            (Access::Read { .. }, _) => "only reads, outside the project",
            (_, Class::Mcp | Class::McpRead) => {
                "through an MCP server, outside the sandbox: it can send its arguments out"
            }
            (_, Class::WebFetch) => {
                "reads a web page: its address goes out to that site"
            }
            _ => "in the session",
        }
    }
}

pub(crate) struct FileAccess {
    pub path: PathBuf,
    pub sensitive: bool,
    pub exempt: bool,
}

impl ToolContext {
    pub(crate) fn set_sandbox(&mut self, sandbox: &Sandbox, mode: Mode, spill: PathBuf) {
        self.spill_root = Some(spill.clone());
        self.roots.push(spill);
        self.roots.extend(sandbox.files.added.iter().cloned());
        self.file_policy = sandbox.files.clone();
        self.mode = mode;
        self.offline = sandbox.offline();
        self.hidden = sandbox.hidden.clone();
        (self.shell_profile, self.network_profile) = if mode == Mode::Plan {
            (sandbox.read_only_profile.clone(), None)
        } else {
            (sandbox.profile.clone(), sandbox.network_profile.clone())
        };
    }

    pub(crate) fn prepare(
        &mut self,
        class: Class,
        name: &str,
        input: &Value,
    ) -> Result<Access, String> {
        if class == Class::Shell && name == "Bash" {
            let sandboxed = self.shell_profile.is_some() && !flag_of(input, "unsandboxed");
            if sandboxed && self.offline && flag_of(input, "network") {
                return Ok(Access::Networked);
            }
            return Ok(Access::Shell { sandboxed });
        }
        let Some((key, default)) = target(class, name) else {
            return Ok(Access::Standard);
        };
        let given = text_of(input, key).unwrap_or(default);
        if class == Class::Read {
            if let Some(path) = self.spill_file(given) {
                self.file_access = Some(FileAccess {
                    path,
                    sensitive: false,
                    exempt: true,
                });
                return Ok(Access::Read {
                    outside: false,
                    sensitive: false,
                });
            }
            if name == "Read" {
                if let Some(path) = self.skill_file(given) {
                    self.file_access = Some(FileAccess {
                        path,
                        sensitive: false,
                        exempt: true,
                    });
                    return Ok(Access::Read {
                        outside: false,
                        sensitive: false,
                    });
                }
            }
        }
        let path = match self.file_policy.matches(&self.cwd, given) {
            Ok(path) => path,
            Err(e) if e == DENIED_PATH => return Ok(Access::Blocked),
            Err(e) => return Err(e),
        };
        let in_spill = class == Class::Read
            && self
                .spill_root
                .as_ref()
                .and_then(|root| root.canonicalize().ok())
                .is_some_and(|root| path.starts_with(root));
        let outside = !path.starts_with(&self.cwd) && !in_spill;
        let sensitive = sensitive(&path) || sensitive(Path::new(given));
        self.file_access = Some(FileAccess {
            path,
            sensitive,
            exempt: false,
        });
        Ok(match class {
            Class::Read => Access::Read { outside, sensitive },
            _ => Access::Edit { outside },
        })
    }

    fn spill_file(&self, given: &str) -> Option<PathBuf> {
        let root = self.spill_root.as_ref()?.canonicalize().ok()?;
        let path = self.cwd.join(given).canonicalize().ok()?;
        (path.starts_with(&root) && path.is_file()).then_some(path)
    }

    fn skill_file(&self, given: &str) -> Option<PathBuf> {
        if self.skill_roots.is_empty() {
            return None;
        }
        let path = self.cwd.join(given).canonicalize().ok()?;
        (self.in_skill(&path) && !sensitive(&path)).then_some(path)
    }

    fn in_skill(&self, path: &Path) -> bool {
        self.skill_roots.iter().any(|root| path.starts_with(root))
    }

    pub(crate) fn detail(
        &self,
        access: &Access,
        tool: &dyn Tool,
        name: &str,
        input: &Value,
    ) -> String {
        let mut detail = tool.detail(input);
        if let Some((key, default)) = target(tool.class(), name) {
            if detail.is_empty() {
                detail = text_of(input, key).unwrap_or(default).to_string();
            }
        }
        if matches!(
            access,
            Access::Read { outside: true, .. } | Access::Edit { outside: true }
        ) {
            if let Some(file) = &self.file_access {
                detail.push_str(&format!(
                    " [outside the session folder: {}]",
                    file.path.display()
                ));
            }
        }
        if matches!(access, Access::Shell { sandboxed: false }) && !flag_of(input, "unsandboxed") {
            detail.push_str(" [without sandbox]");
        }
        detail
    }

    pub(crate) fn grant(&self, tool: &dyn Tool, name: &str, input: &Value) -> String {
        let grant = tool.grant(input);
        if tool.class() == Class::Edit && !grant.starts_with(ONCE) {
            if let Some(file) = &self.file_access {
                let path = file.path.strip_prefix(&self.cwd).unwrap_or(&file.path);
                return edit_grant(name, &path.to_string_lossy());
            }
        }
        grant
    }

    pub(crate) fn searchable(&self, path: &Path) -> bool {
        let checked = self.file_access.as_ref().filter(|access| access.exempt);
        if checked.is_some_and(|access| access.path == path) {
            return true;
        }
        if self.file_policy.denied(path) && !self.in_skill(path) || self.hidden.unreadable(path) {
            return false;
        }
        let allow_sensitive = self.mode == Mode::Full
            || self
                .file_access
                .as_ref()
                .is_some_and(|access| access.sensitive);
        if !allow_sensitive && sensitive(path) {
            return false;
        }
        if !path.is_symlink() {
            return true;
        }
        path.canonicalize().is_ok_and(|real| {
            (!self.file_policy.denied(&real) || self.in_skill(&real))
                && (allow_sensitive || !sensitive(&real))
        })
    }
}

pub(crate) fn prompt_grant(grant: &str, gate: &Gate) -> String {
    if *gate == Gate::AskOnce && !grant.starts_with(ONCE) {
        format!("{ONCE}{grant}")
    } else {
        grant.to_string()
    }
}

#[cfg(test)]
#[path = "sandbox_permissions_tests.rs"]
mod tests;
