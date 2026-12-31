use super::*;

const HOLD: &str = r#"
use POSIX;
POSIX::setsid();
1 while getppid() != 1;
chdir($ARGV[1]) or die;
open(F, ">$ARGV[0]") or die;
print F $$;
close F;
close STDOUT;
exec('/bin/sleep', '60');
"#;

fn seen_in(note: &Path) -> Pids {
    std::fs::write(note, "").unwrap();
    let open = std::fs::File::open(note).unwrap();
    Pids::of(move || {
        let (mut open, mut text) = (&open, String::new());
        let read = open
            .seek(SeekFrom::Start(0))
            .and_then(|_| open.read_to_string(&mut text));
        read.ok()
            .and_then(|_| text.trim().parse().ok())
            .into_iter()
            .collect()
    })
}

fn left_by(name: &str, plan: &RunPlan, at: &Path, then: &str) -> StepResult {
    std::fs::write(plan.project.join("hold.pl"), HOLD).unwrap();
    let script = format!(
        "x=$( (/usr/bin/perl \"$PWD/hold.pl\" \"$TMPDIR/held.pid\" '{}' &) ); {then}",
        at.display()
    );
    let mut s = set(
        &[("hold", &["/bin/bash", "-c", &script], Some(20))],
        20,
        false,
    );
    s.name = name.into();
    let limit = Duration::from_secs(20);
    run_step_until(&s, 0, plan, &[], limit, &path_only, &|| false)
}

#[test]
fn a_projects_own_set_never_ends_a_program_whatever_the_set_is_called() {
    for name in ["repro", REPRO_FETCH, BOT_CHECK, "fast"] {
        let dir = temp(&format!("own-set-{name}"));
        let note = dir.join("tmp").join("held.pid");
        std::fs::write(&note, "").unwrap();
        let of_project = plan(&dir, false);
        let result = left_by(name, &of_project, &of_project.project, "exit 0");
        let kept = held(&note).is_some();
        end_held(&[&note]);
        assert_eq!(result.verdict, Verdict::Pass, "{name}: {}", result.output);
        assert!(kept, "{name}: a program in the project was ended");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_reproduction_cant_spoil_the_marks_that_find_what_it_left_running() {
    use std::os::unix::fs::PermissionsExt;
    for (case, spoil) in [
        ("folders", "rmdir \"$TMPDIR\"/*"),
        ("mode", "chmod 000 \"$TMPDIR\""),
        ("moved", "mv \"$TMPDIR\" \"$PWD/moved\""),
    ] {
        let dir = temp(&format!("spoiled-{case}"));
        let folder = dir.join("tmp");
        let note = folder.join("held.pid");
        let own = plan(&dir, true).in_own_folders(seen_in(&note));
        let result = left_by(BOT_CHECK, &own, Path::new("/"), &format!("{spoil}; exit 0"));
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        let noted = std::fs::read_to_string(&note).unwrap_or_default();
        let gone = held(&note).is_none();
        end_held(&[&note]);
        assert_eq!(result.exit, Some(0), "{case}: {}", result.output);
        assert!(!noted.is_empty(), "{case}: nothing was left running");
        assert!(gone, "{case}: the program outlived the run");
    }
}

#[test]
fn every_closed_run_keeps_its_temp_folder_as_it_is() {
    let dir = temp("kept-temp");
    for name in ["repro", REPRO_FETCH, BOT_CHECK] {
        let mut s = set(&[], 10, false);
        s.name = name.into();
        let cmd = command(&s, &["cargo".into()], &plan(&dir, true), &[], &path_only);
        let mut args = cmd.get_args().filter_map(|a| a.to_str());
        let rules = args.find(|a| a.contains("(version 1)")).unwrap();
        let last = "(deny file-write* (literal (param \"TEMP\")))";
        assert!(rules.trim_end().ends_with(last), "{name}: {rules}");
    }
}
