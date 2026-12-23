use super::Identifier;
use notchling_engine::contract::{caller, Tool};
use notchling_engine::tools::codex::caller as codex;
use std::path::PathBuf;

pub(super) struct CodexRun {
    pub pid: u32,
    pub session: String,
    pub folder: Option<String>,
}

impl Identifier {
    pub(super) fn codex_thread(&self, chain: &[u32], other: Option<u32>) -> Option<CodexRun> {
        let sessions = self.codex_home.as_ref()?.join("sessions");
        let sessions = self.procs.resolve(&sessions)?;
        let claimed = self
            .procs
            .env_var(*chain.first()?, caller::variable(Tool::Codex)?)?;
        let pid = chain
            .iter()
            .skip(1)
            .take_while(|pid| Some(**pid) != other)
            .copied()
            .find(|pid| self.is_codex(*pid))?;
        let started = self.procs.start_time(pid)?;
        if !self
            .procs
            .signed_by(pid, codex::SIGNING_TEAM, codex::SIGNING_IDENTIFIER)
        {
            return None;
        }
        let written = self.procs.written_files(pid);
        if self.procs.start_time(pid) != Some(started) {
            return None;
        }
        let proven = codex::proven(&written, &sessions, claimed.trim())?;
        Some(CodexRun {
            pid,
            session: proven.session,
            folder: proven.folder,
        })
    }

    fn is_codex(&self, pid: u32) -> bool {
        self.procs
            .exe(pid)
            .and_then(|exe| self.procs.resolve(&exe))
            .is_some_and(|exe| {
                codex::is_program(
                    &exe,
                    &self.home,
                    &|p: &std::path::Path| -> Option<PathBuf> { self.procs.resolve(p) },
                )
            })
    }
}
