use std::path::Path;

use crate::control::Command;
use crate::tools::agy_sidecar::ids::is_uuid;

pub fn remove_command(binary: &str, home: &Path, session: &str) -> Option<Command> {
    is_uuid(session).then(|| {
        Command::new(&[binary, "conversations", "clean", "--yes", session])
            .in_dir(&home.to_string_lossy())
            .with_env("HOME", Some(&home.to_string_lossy()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_targets_one_conversation_in_the_configured_home() {
        let session = "d67413c2-a0f3-4381-8a8e-e98b541d6d76";
        let command = remove_command("/fixture/agy", Path::new("/fixture"), session).unwrap();
        assert_eq!(
            command.argv,
            ["/fixture/agy", "conversations", "clean", "--yes", session]
        );
        assert_eq!(command.cwd.as_deref(), Some("/fixture"));
        assert_eq!(command.env["HOME"].as_deref(), Some("/fixture"));
        for invalid in ["", "--older-than", "../another-session", "some name"] {
            assert!(remove_command("/fixture/agy", Path::new("/fixture"), invalid).is_none());
        }
    }
}
