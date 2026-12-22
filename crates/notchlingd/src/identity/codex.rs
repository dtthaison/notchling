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
        let (pid, written) = chain
            .iter()
            .skip(1)
            .take_while(|pid| Some(**pid) != other)
            .filter(|pid| self.is_codex(**pid))
            .map(|pid| (*pid, self.procs.written_files(*pid)))
            .find(|(_, written)| codex::holds_a_thread(written, &sessions))?;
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
