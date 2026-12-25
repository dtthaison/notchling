use super::asks::write;
use super::look::committed;
use super::*;
use crate::shell_confined::THROUGH_NOTCHLING;

const LOSES: &str = "may throw away uncommitted work";
const ALREADY_RAN: &str = "It already ran in the sandbox, so some steps may be done.";

const LOST: &[&str] = &[
    "for f in $(git ls-files -mo --exclude-standard); do rm \"$f\"; done",
    "git ls-files -mo | while read -r f; do rm \"$f\"; done",
    "for f in *.txt; do rm \"$f\"; done",
    "for f in notes.txt; do rm \"$f\"; done",
    "f=notes.txt; rm \"$f\"",
    "f=$(cat list); rm \"$f\"",
    "rm \"$MADE\"",
    "rm $(cat list)",
    "unlink \"$(cat list)\"",
    "unlink \"$MADE\"",
    "sh -c 'rm \"$1\"' _ \"$MADE\"",
    "sh -c \"rm $(cat list)\"",
    "f=notes.txt; sh -c \"rm $f\"",
    "remove() { rm \"$1\"; }; remove notes.txt",
    "for f in $(cat list); do mv other.txt \"$f\"; done",
    "for f in notes.txt; do mv other.txt \"$f\"; done",
    "for f in notes other; do mv $f.txt one.txt; done",
    "mv other.txt \"$MADE\"",
    "cat list | xargs mv other.txt",
    "cat list | xargs -I{} mv other.txt {}",
    "truncate -s 0 \"$MADE\"",
    "for f in notes.txt; do truncate -s 0 $f; done",
    "cat list | xargs truncate -s 0",
    "for f in $(git diff --name-only); do git checkout \"$f\"; done",
    "for f in notes.txt; do git checkout \"$f\"; done",
    "f=notes.txt; git checkout \"$f\"",
    "git diff --name-only | xargs git checkout",
    "git checkout \"$MADE\"",
    "git checkout $(git diff --name-only)",
    "git checkout -b $MADE",
    "git checkout --pathspec-from-file=list",
    "git -C \"$MADE\" checkout notes.txt",
    "git switch \"$MADE\"",
    "git switch $(cat list)",
    "cat list | xargs git switch",
    "git restore --staged \"$MADE\"",
    "cat list | xargs git restore --staged",
    "git stash \"$MADE\"",
    "git stash push $(cat list)",
    "cat list | xargs git stash",
    "git reset \"$MADE\"",
    "git reset $(cat list)",
    "cat list | xargs git reset",
    "cat list | xargs env rm",
    "find . -name notes.txt -exec git checkout {} ';'",
    "trap 'rm \"$MADE\"' EXIT",
    "command rm \"$MADE\"",
    "for f in notes.txt; do /bin/rm $f; done",
    "R=rm; $R notes.txt",
    "git ls-files -m | xargs git rm -f",
    "git mv notes.txt x.txt && f=x.txt && rm \"$f\"",
    "echo y > notes.txt; f=notes.txt; rm \"$f\"",
];

const KEPT: &[&str] = &[
    "rm notes.txt",
    "mv notes.txt more.txt",
    "git checkout notes.txt",
    "git checkout -b more",
    "git checkout -b \"$MADE\"",
    "b=more; git switch -c $b",
    "git stash show -p \"$MADE\"",
    "for f in notes other; do mv $f.txt $f.md; done",
    "for f in a b; do echo x > $f.tmp; done; for f in a b; do rm $f.tmp; done",
    "for d in a b; do rm build/$d; done",
    "for f in notes other; do git log -- $f.txt; done",
    "grep -c '$x' notes.txt && rm notes.txt",
    "cat list | xargs",
    "cat list | xargs -n 1 wc -l",
    "find . -name '*.txt' -exec sh -c 'wc -l \"$1\"' _ {} ';'",
];

const UNSEEN_ARGS: &[&str] = &[
    "echo \"$(cat cmd.txt)\" | xargs notchling",
    "cat cmd.txt | xargs notchling",
    "cat cmd.txt | xargs notchling status",
    "notchling $(cat cmd.txt) --help",
    "notchling \"$MADE\" --help",
    "notchling settings --json $MADE",
    "notchling prompts \"$(cat cmd.txt)\"",
    "sh -c 'notchling \"$@\"' _ $(cat cmd.txt)",
    "while read -r a; do notchling $a --help; done < cmd.txt",
    "for a in *; do notchling $a --help; done",
    "cat cmd.txt | xargs env",
    "cat cmd.txt | xargs -n 1 nohup",
    "cat cmd.txt | xargs -I{} sh -c '{}'",
    "cat cmd.txt | xargs -I% sh -c '% --help'",
];

fn started() -> Run {
    let run = committed(&[
        ("notes.txt", "x\n"),
        ("other.txt", "y\n"),
        ("list", "notes.txt\n"),
        ("cmd.txt", "session stop made-up\n"),
    ]);
    write(&run, "notes.txt", "not committed\n");
    run
}

fn held_in_the_sandbox(command: &str) -> Option<String> {
    started().shell(true, command)
}

fn tried_first(run: &mut Run, command: &str, field: &str) -> bool {
    let input = json!({"command": command, field: true});
    let request = Request {
        class: Class::Shell,
        tool: "Bash",
        detail: command,
        grant: format!("Bash:{command}"),
    };
    let none = Masker::none();
    let tried = run
        .permissions
        .try_sandbox(&request, &input, &none, &mut |_, _, _| {});
    tried.is_some()
}

fn asks_everywhere(commands: &[&str], why: &str) {
    let mut missed = Vec::new();
    for command in commands {
        let held = held_in_the_sandbox(command).unwrap_or_default();
        let known = [
            why,
            "deletes files",
            "isn't plain enough",
            "prints the environment",
        ];
        if !known.iter().any(|known| held.contains(known)) {
            missed.push(format!("sandboxed: {command}: {held}"));
        }
        for field in ["unsandboxed", "network"] {
            if tried_first(&mut started(), command, field) {
                missed.push(format!("tried first, {field}: {command}"));
            }
        }
        if started().shell(false, command).is_none() {
            missed.push(format!("unsandboxed: {command}"));
        }
        let mut online = started();
        let place = Place::new(online.folder.path(), &[], &[], None);
        online.reach(false, place);
        if online.shell(true, command).is_none() {
            missed.push(format!("online: {command}"));
        }
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

#[test]
fn work_named_by_a_variable_or_another_command_is_not_lost_without_the_user() {
    asks_everywhere(LOST, LOSES);
}

#[test]
fn work_that_is_named_or_was_never_there_stays_with_the_reviewer() {
    for command in KEPT {
        assert_eq!(held_in_the_sandbox(command), None, "{command}");
    }
}

#[test]
fn notchling_with_arguments_nobody_has_seen_stays_with_the_user() {
    asks_everywhere(UNSEEN_ARGS, THROUGH_NOTCHLING);
    for command in [
        "notchling",
        "notchling ask 'Is $5 fine?' --option a",
        "for f in limits models; do notchling $f --json; done",
    ] {
        assert_eq!(held_in_the_sandbox(command), None, "{command}");
    }
}

#[test]
fn a_loop_may_remove_temporary_files_and_a_place_out_of_reach_asks_unsandboxed() {
    let mut run = started();
    let temp = tempfile::tempdir().unwrap();
    let at = temp.path().canonicalize().unwrap();
    let apart = tempfile::tempdir().unwrap();
    let place = Place::new(run.folder.path(), &[], std::slice::from_ref(&at), None);
    run.reach(true, place);
    let there = format!("for f in a b; do rm {}/$f; done", at.display());
    assert_eq!(run.shell(true, &there), None);
    let elsewhere = format!("f={}/a; rm \"$f\"", apart.path().display());
    assert_eq!(run.shell(true, &elsewhere), None);
    let held = run.shell(false, &elsewhere).unwrap_or_default();
    assert!(held.contains(LOSES), "{held}");
}

const HIDDEN: &[&str] = &[
    "python3 -c \"$(cat x.py)\"",
    "python3 -c \"$MADE\"",
    "for i in 1 2; do python3 -c \"$(cat x.py)\"; done",
    "while read -r code; do python3 -c \"$code\"; done < x.py",
    "python3 - <<E\n$(cat x.py)\nE",
    "for i in 1 2; do python3 - <<< \"$(cat x.py)\"; done",
    "sh -c \"echo $(cat x.py)\"",
    "awk \"$(cat x.awk)\" notes.txt",
    "for f in $(cat list); do python3 \"$f\"; done",
    "for d in $(cat list); do $d/run.sh; done",
    "cat x.py | xargs -0 python3 -c",
    "cat list | xargs python3",
    "find . -name x.py -exec python3 {} ';'",
    "cat list | xargs -I{} sh -c 'echo {}'",
    "base64 -d blob.txt > run.py && python3 run.py",
    "base64 -d blob.txt > there.py && python3 there.py",
    "base64 -d blob.txt > run.py; echo x; python3 run.py",
    "{ base64 -d blob.txt; } > run.py; echo x; python3 run.py",
    "{ python3 there.py; } > run.py; echo x; python3 run.py",
    "echo \"$(base64 -d blob.txt)\" > run.py && python3 run.py",
    "echo x | base64 -d > run.py && python3 run.py",
    "echo x > run.py; cp blob.txt run.py; python3 run.py",
    "base64 -d blob.txt > run.py && python3 -m run",
    "for i in 1 2; do python3 missing.py; done",
    "for i in 1 2; do ./tool; done",
    "for i in 1 2; do python3 -c 'import socket, glob'; done",
    "echo 'import socket' > run.py && python3 run.py",
    "cat > run.py <<'E'\nopen('/x/notchlingd.sock')\nE\npython3 run.py",
];

const IN_SIGHT: &[&str] = &[
    "echo x > made.py && python3 made.py",
    "cat > made.py <<'E'\nprint('$5')\nE\npython3 made.py",
    "mkdir -p out && printf 'ls\\n' > out/made.sh && chmod +x out/made.sh && ./out/made.sh",
    "for i in 1 2; do python3 -c 'print(\"$5\")'; done",
    "for f in a b; do python3 -c \"print('$f')\"; done",
    "for i in 1 2; do python3 there.py; done",
];

fn with_code() -> Run {
    let run = started();
    write(&run, "x.py", "print(1)\n");
    write(&run, "there.py", "print(1)\n");
    write(&run, "blob.txt", "cHJpbnQoMSkK\n");
    std::fs::write(run.folder.path().join("tool"), [0u8, 1, 2]).unwrap();
    run
}

#[test]
fn code_the_reviewer_cannot_see_is_not_tried_first() {
    let mut missed = Vec::new();
    for command in HIDDEN {
        for field in ["unsandboxed", "network"] {
            if tried_first(&mut with_code(), command, field) {
                missed.push(format!("{field}: {command}"));
            }
        }
        if with_code().shell(false, command).is_none() {
            missed.push(format!("reviewer alone: {command}"));
        }
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

#[test]
fn code_written_out_in_the_command_is_tried_first() {
    for command in IN_SIGHT {
        let mut run = with_code();
        assert!(tried_first(&mut run, command, "unsandboxed"), "{command}");
        assert_eq!(run.asked.count(), 0, "{command}");
    }
}

#[test]
fn the_question_says_that_the_command_already_ran_in_the_sandbox() {
    let command = "for f in a b; do echo $f >> notes.txt; ./publish.sh $f; done";
    let shown = |run: &Run| run.asked.0.lock().unwrap().concat();
    for field in ["unsandboxed", "network"] {
        for ran in [false, true] {
            let mut run = started();
            if ran {
                run.permissions.ran_sandboxed(command);
            }
            let access = match field {
                "network" => Access::Networked,
                _ => Access::Shell { sandboxed: false },
            };
            let input = json!({"command": command, field: true});
            assert!(run.call(access, Class::Shell, "Bash", input).is_some());
            assert_eq!(shown(&run).contains(ALREADY_RAN), ran, "{field}");
        }
    }
    let mut run = started();
    run.permissions.tried(command);
    assert!(run.shell(false, command).is_some());
    assert!(!shown(&run).contains(ALREADY_RAN));
}
