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

#[cfg(target_os = "macos")]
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

#[cfg(target_os = "macos")]
const LEAVES: &str = r#"
use POSIX;
my ($note, $seen) = @ARGV;
my $kid = fork;
if (!$kid) {
    setsid;
    chdir '/';
    exec '/usr/bin/tail', '-f', '/dev/null';
}
open(F, ">$note") or die;
print F $kid;
close F;
1 until -e $seen;
"#;

#[cfg(target_os = "macos")]
#[test]
fn a_program_whose_parent_ended_goes_with_the_job_that_knew_it_and_no_other_does() {
    use crate::checks::procs::ident_of;
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = temp("known-orphan");
    let (note, seen) = (dir.join("kid.pid"), dir.join("seen"));
    std::fs::write(dir.join("project").join("leaves.pl"), LEAVES).unwrap();
    let mut other = std::process::Command::new("/bin/cat")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let (known, alone) = (
        AtomicBool::new(false),
        std::sync::Arc::new(AtomicBool::new(false)),
    );
    let (at, flag, went) = (note.clone(), seen.clone(), alone.clone());
    let own = Pids::started_here(Vec::new());
    let pids = Pids::of(move || {
        if known.load(Ordering::SeqCst) {
            std::fs::write(&flag, "").unwrap();
        }
        let list = own.list();
        let kid = std::fs::read_to_string(&at).ok();
        let kid: Option<u32> = kid.and_then(|text| text.trim().parse().ok());
        if kid.is_some_and(|kid| list.contains(&kid)) {
            known.store(true, Ordering::SeqCst);
        }
        if kid
            .and_then(ident_of)
            .is_some_and(|(_, parent)| parent == 1)
        {
            went.store(true, Ordering::SeqCst);
        }
        list
    });
    let script = format!(
        "/usr/bin/perl \"$PWD/leaves.pl\" '{}' '{}'; exec /usr/bin/tail -f /dev/null",
        note.display(),
        seen.display()
    );
    let mut s = set(&[("hold", &["/bin/sh", "-c", &script], Some(5))], 5, false);
    s.name = BOT_CHECK.into();
    let limit = Duration::from_secs(5);
    let own = plan(&dir, false).in_own_folders(pids);
    let result = run_step_until(&s, 0, &own, &[], limit, &path_only, &|| false);
    let gone = wait_gone(&note);
    end_held(&[&note]);
    let spared = other.try_wait().unwrap().is_none();
    drop(other.stdin.take());
    other.wait().unwrap();
    assert_eq!(result.verdict, Verdict::Timeout, "{}", result.output);
    assert!(alone.load(Ordering::SeqCst), "its parent never ended");
    assert!(gone, "the program outlived the job");
    assert!(spared, "a program the job never started was ended");
}

#[test]
fn a_plan_can_keep_what_a_step_prints_apart_from_its_errors() {
    let dir = temp("apart");
    let kept = dir.join("kept");
    let mut apart = plan(&dir, false);
    apart.stdout = Some(std::fs::File::create(&kept).unwrap().into());
    let script = "echo printed; echo failed >&2";
    let s = set(&[("say", &["/bin/sh", "-c", script], Some(20))], 20, false);
    let result = run_set(&s, &apart, &path_only, &ok);
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), "printed\n");
    assert_eq!(result.steps[0].output, "failed\n");
}

fn rules_of(name: &str, plan: &RunPlan) -> String {
    let mut s = set(&[], 10, false);
    s.name = name.into();
    let cmd = command(&s, &["cargo".into()], plan, &[], &path_only);
    let mut args = cmd.get_args().filter_map(|a| a.to_str());
    args.find(|a| a.contains("(version 1)")).unwrap().into()
}

#[test]
fn only_our_own_runs_must_keep_their_temp_folder_as_it_is() {
    let dir = temp("kept-temp");
    let kept = "(deny file-write* (literal (param \"TEMP\")))";
    for name in ["repro", REPRO_FETCH, BOT_CHECK] {
        let own = plan(&dir, true).in_own_folders(Pids::of(Vec::new));
        let rules = rules_of(name, &own);
        assert!(rules.trim_end().ends_with(kept), "{name}: {rules}");
    }
    let rules = rules_of("fast", &plan(&dir, true));
    assert!(!rules.contains(kept), "{rules}");
}

#[cfg(target_os = "macos")]
#[test]
fn a_projects_own_set_may_change_and_clear_its_temp_folder() {
    let dir = temp("own-temp");
    let script = "chmod 700 \"$TMPDIR\" && rm -rf \"$TMPDIR\"";
    let s = set(
        &[("tidy", &["/bin/bash", "-c", script], Some(20))],
        20,
        false,
    );
    let result = run_set(&s, &plan(&dir, true), &path_only, &ok);
    assert_eq!(result.verdict, Verdict::Pass, "{}", result.steps[0].output);
    assert!(!dir.join("tmp").exists());
}
