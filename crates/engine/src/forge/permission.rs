use super::{CheckRun, Forge, ForgeError, RepoId};
use crate::machines::morning::GhIssue;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Permission {
    Issues,
    Comment,
    Push,
    Pr,
    Merge,
    Release,
}

impl Permission {
    pub const ALL: [Permission; 6] = [
        Permission::Issues,
        Permission::Comment,
        Permission::Push,
        Permission::Pr,
        Permission::Merge,
        Permission::Release,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Permission::Issues => "issues",
            Permission::Comment => "comment",
            Permission::Push => "push",
            Permission::Pr => "pr",
            Permission::Merge => "merge",
            Permission::Release => "release",
        }
    }

    pub fn parse(text: &str) -> Option<Permission> {
        Permission::ALL.into_iter().find(|p| p.key() == text.trim())
    }

    pub fn title(self) -> &'static str {
        use crate::words::github as w;
        match self {
            Permission::Issues => w::permissions_issues_title(),
            Permission::Comment => w::permissions_comment_title(),
            Permission::Push => w::permissions_push_title(),
            Permission::Pr => w::permissions_pr_title(),
            Permission::Merge => w::permissions_merge_title(),
            Permission::Release => w::permissions_release_title(),
        }
    }

    pub fn detail(self) -> &'static str {
        use crate::words::github as w;
        match self {
            Permission::Issues => w::permissions_issues_detail(),
            Permission::Comment => w::permissions_comment_detail(),
            Permission::Push => w::permissions_push_detail(),
            Permission::Pr => w::permissions_pr_detail(),
            Permission::Merge => w::permissions_merge_detail(),
            Permission::Release => w::permissions_release_detail(),
        }
    }

    pub fn off_text(self) -> &'static str {
        use crate::words::github as w;
        match self {
            Permission::Issues => w::permissions_off_issues(),
            Permission::Comment => w::permissions_off_comment(),
            Permission::Push => w::permissions_off_push(),
            Permission::Pr => w::permissions_off_pr(),
            Permission::Merge => w::permissions_off_merge(),
            Permission::Release => w::permissions_off_release(),
        }
    }

    pub fn refusal(self, project: &str) -> String {
        crate::words::github::permissions_off(self.key(), project)
    }
}

pub trait Gate: Send + Sync {
    fn allows(&self, project: &str, permission: Permission) -> bool;

    fn allows_user(&self, project: &str, permission: Permission) -> bool {
        self.allows(project, permission)
    }
}

pub struct Open;

impl Gate for Open {
    fn allows(&self, _project: &str, _permission: Permission) -> bool {
        true
    }
}

pub fn check(gate: &dyn Gate, project: &str, permission: Permission) -> Result<(), String> {
    if gate.allows(project, permission) {
        Ok(())
    } else {
        Err(permission.refusal(project))
    }
}

pub struct GatedForge {
    inner: Arc<dyn Forge>,
    gate: Arc<dyn Gate>,
}

impl GatedForge {
    pub fn new(inner: Arc<dyn Forge>, gate: Arc<dyn Gate>) -> GatedForge {
        GatedForge { inner, gate }
    }

    fn may(&self, repo: &RepoId, permission: Permission) -> Result<(), ForgeError> {
        check(self.gate.as_ref(), &repo.slug(), permission).map_err(ForgeError::denied)
    }

    fn may_by_user(&self, repo: &RepoId, permission: Permission) -> Result<(), ForgeError> {
        if self.gate.allows_user(&repo.slug(), permission) {
            Ok(())
        } else {
            Err(ForgeError::denied(permission.refusal(&repo.slug())))
        }
    }
}

impl Forge for GatedForge {
    fn issues_with_label(&self, repo: &RepoId, label: &str) -> Result<Vec<GhIssue>, ForgeError> {
        self.inner.issues_with_label(repo, label)
    }

    fn comment_issue(&self, repo: &RepoId, number: i64, body: &str) -> Result<(), ForgeError> {
        self.may(repo, Permission::Comment)?;
        self.inner.comment_issue(repo, number, body)
    }

    fn relabel_issue(
        &self,
        repo: &RepoId,
        number: i64,
        add: &[&str],
        remove: &[&str],
    ) -> Result<(), ForgeError> {
        self.may(repo, Permission::Issues)?;
        self.inner.relabel_issue(repo, number, add, remove)
    }

    fn close_issue(&self, repo: &RepoId, number: i64, comment: &str) -> Result<(), ForgeError> {
        self.may(repo, Permission::Issues)?;
        self.inner.close_issue(repo, number, comment)
    }

    fn approve_pull(&self, repo: &RepoId, number: u64) -> Result<(), ForgeError> {
        self.may(repo, Permission::Comment)?;
        self.inner.approve_pull(repo, number)
    }

    fn merge_pull(
        &self,
        repo: &RepoId,
        number: u64,
        head: &str,
        auto: bool,
    ) -> Result<(), ForgeError> {
        self.may(repo, Permission::Merge)?;
        self.inner.merge_pull(repo, number, head, auto)
    }

    fn merge_pull_by_user(
        &self,
        repo: &RepoId,
        number: u64,
        head: &str,
        auto: bool,
    ) -> Result<(), ForgeError> {
        self.may_by_user(repo, Permission::Merge)?;
        self.inner.merge_pull(repo, number, head, auto)
    }

    fn post_check_run(&self, repo: &RepoId, run: &CheckRun) -> Result<(), ForgeError> {
        self.inner.post_check_run(repo, run)
    }
}

#[derive(Default)]
pub struct Late(std::sync::Mutex<Option<std::sync::Weak<dyn Gate>>>);

impl Late {
    pub fn link(&self, gate: Arc<dyn Gate>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::downgrade(&gate));
    }
}

impl Gate for Late {
    fn allows(&self, project: &str, permission: Permission) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|gate| gate.upgrade())
            .is_some_and(|gate| gate.allows(project, permission))
    }

    fn allows_user(&self, project: &str, permission: Permission) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|gate| gate.upgrade())
            .is_some_and(|gate| gate.allows_user(project, permission))
    }
}
