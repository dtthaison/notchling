use super::*;

const FOLDER: &str = "/work/app";

fn inside(line: &str) -> bool {
    let words: Vec<String> = line.split(' ').map(String::from).collect();
    stays_inside(&words, Path::new(FOLDER))
}

#[test]
fn commands_that_stay_in_the_folder_pass() {
    for line in [
        "cargo test --locked -p notchling-engine",
        "cargo build --target-dir target",
        "cargo build --target-dir=target",
        "git diff main..HEAD -- src/lib.rs",
        "git log --oneline -n 5",
        "git diff --name-only",
        "python3 tools/strip_comments.py --check",
        "cat /work/app/src/lib.rs",
        "/usr/bin/git status",
    ] {
        assert!(inside(line), "{line}");
    }
}

#[test]
fn arguments_that_leave_the_folder_are_refused() {
    for line in [
        "git diff --output /tmp/x",
        "git diff --output=x",
        "git diff --outp=x",
        "git diff -o x",
        "git diff -po x",
        "git diff --no-index /etc/passwd a",
        "git diff --no-i a b",
        "cargo test --manifest-path other/Cargo.toml",
        "cargo test --manifest-path=other/Cargo.toml",
        "cargo build --target-dir /tmp/t",
        "cargo build --target-dir=/tmp/t",
        "cargo build --target-dir build",
        "cargo build --target-dir",
        "cat /etc/hosts",
        "cat /work/application/x",
        "cat ../other/x",
        "cat src/../../x",
        "git -C .. status",
        "cargo test --config=/etc/x.toml",
        "cat ~/x",
    ] {
        assert!(!inside(line), "{line}");
    }
}

#[test]
fn an_env_prefix_takes_plain_names_and_values_only() {
    assert_eq!(
        env_rest("env PYTHONPATH=tools/guard python3 -m guard lint"),
        Some("python3 -m guard lint")
    );
    assert_eq!(env_rest("env A=1 B_2=x.y python3"), Some("python3"));
    assert_eq!(env_rest("cargo test"), Some("cargo test"));
    for bad in [
        "env",
        "env python3",
        "env -i python3",
        "env PATH=/usr/bin python3",
        "env P=../x python3",
        "env P=~/x python3",
        "env 1A=x python3",
        "env A-B=x python3",
        "env A=$HOME python3",
        "env A=a;b python3",
        "env A= python3",
        "env A=x",
    ] {
        assert_eq!(env_rest(bad), None, "{bad}");
    }
}

#[test]
fn claude_is_denied_each_argument_that_leaves_the_folder() {
    for pattern in [
        "Bash(* --output*)",
        "Bash(* --no-index*)",
        "Bash(* --manifest-path*)",
        "Bash(* /*)",
        "Bash(* ../*)",
    ] {
        assert!(CLAUDE_DENIED.contains(&pattern), "{pattern}");
    }
    assert!(CLAUDE_DENIED
        .iter()
        .all(|p| p.starts_with("Bash(") && p.ends_with(')')));
}
