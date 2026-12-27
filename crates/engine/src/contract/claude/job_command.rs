use crate::control::{Command, CONFIG_DIR_VAR};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobCommand<'a> {
    Stop(&'a str),
    Respawn(&'a str),
    Start {
        resumes: bool,
        lane: Option<&'a str>,
    },
    Other,
}

pub fn read(command: &Command) -> JobCommand<'_> {
    let words: Vec<&str> = command.argv.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["claude", "stop", job] => JobCommand::Stop(job),
        ["claude", "respawn", job] => JobCommand::Respawn(job),
        ["claude", args @ ..] if args.contains(&"--bg") => JobCommand::Start {
            resumes: args.contains(&"--resume"),
            lane: command
                .env
                .get(CONFIG_DIR_VAR)
                .and_then(|lane| lane.as_deref()),
        },
        _ => JobCommand::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_a_command_does_to_a_job() {
        let stop = Command::new(&["claude", "stop", "ab12"]);
        assert_eq!(read(&stop), JobCommand::Stop("ab12"));
        let respawn = Command::new(&["claude", "respawn", "ab12"]);
        assert_eq!(read(&respawn), JobCommand::Respawn("ab12"));
        let start = Command::new(&["claude", "--model", "opus", "--bg"]);
        assert_eq!(
            read(&start),
            JobCommand::Start {
                resumes: false,
                lane: None
            }
        );
        let resume = Command::new(&["claude", "--bg", "--resume", "s-1"]);
        assert_eq!(
            read(&resume.clone().for_config_dir(Some("lane-b"))),
            JobCommand::Start {
                resumes: true,
                lane: Some("lane-b")
            }
        );
        assert_eq!(
            read(&resume.for_config_dir(None)),
            JobCommand::Start {
                resumes: true,
                lane: None
            }
        );
    }

    #[test]
    fn leaves_every_other_command_alone() {
        for argv in [
            &["claude", "auth", "status"][..],
            &["claude", "stop"],
            &["claude", "stop", "ab12", "cd34"],
            &["git", "stop", "ab12"],
            &["git", "--bg", "--resume"],
            &[],
        ] {
            assert_eq!(read(&Command::new(argv)), JobCommand::Other, "{argv:?}");
        }
    }
}
