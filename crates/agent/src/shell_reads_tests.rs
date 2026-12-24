use super::*;
use crate::shell_loose::steps;
use std::path::PathBuf;

fn look_all(commands: &[&str], looks: bool) {
    let root = tempfile::tempdir().unwrap();
    let base = root.path().canonicalize().unwrap();
    let folder = base.join("project");
    std::fs::create_dir_all(folder.join("src")).unwrap();
    std::fs::create_dir_all(base.join("scratch")).unwrap();
    for file in ["src/a.rs", "a.txt", "b.txt", "data.json"] {
        std::fs::write(folder.join(file), "x").unwrap();
    }
    std::fs::write(base.join("private.txt"), "x").unwrap();
    std::os::unix::fs::symlink(base.join("private.txt"), folder.join("link.txt")).unwrap();
    let place = Place::new(&folder, &[], &[base.join("scratch")], Some(&base));
    let inside = folder.display().to_string();
    for command in commands {
        let command = command
            .replace("SCRATCH", &base.join("scratch").display().to_string())
            .replace("PROJECT", &inside);
        let steps = steps(&command, Some(&folder)).unwrap_or_else(|| panic!("{command}"));
        assert_eq!(
            only_looks(&steps, &place, &Printed::by(&steps, &place)),
            looks,
            "{command}"
        );
    }
}

#[test]
fn commands_that_only_look_at_the_project_are_known() {
    look_all(
        &[
            "ls",
            "ls -la src",
            "pwd; ls",
            "cd src && ls",
            "cd PROJECT/src && cat a.rs",
            "cat a.txt | head -20",
            "head -n 5 a.txt b.txt",
            "wc -l src/*.rs",
            "grep -rn \"fn main\" src",
            "grep -rn 'a/b' src",
            "grep -E '^(a|b)' a.txt | sort | uniq -c | sort -rn",
            "rg -n 'x|y' src",
            "rg --files src",
            "find . -name '*.rs' -type f",
            "find . \\( -name '*.rs' -o -name '*.md' \\) -newer a.txt",
            "sed -n '1,40p' src/a.rs",
            "awk '{print $1}' a.txt",
            "awk -F, '{print $2}' a.txt | sort",
            "jq .name data.json",
            "grep -e one -e two a.txt",
            "stat a.txt; du -sh .; df -h .",
            "diff a.txt b.txt",
            "test -f a.txt && echo yes || echo no",
            "[ -d src ] && echo yes",
            "ls SCRATCH",
            "cat a.txt 2>/dev/null || true",
            "cat < a.txt",
            "which python3; python3 --version",
            "command -v cargo",
            "file a.txt",
            "date; uname -a; whoami",
            "git status",
            "git status --short && git diff",
            "git --no-pager log --oneline -5",
            "git diff HEAD~1 -- src",
            "git show HEAD:src/a.rs",
            "git log main..HEAD --stat",
            "git branch -a",
            "git remote -v",
            "git stash list",
            "git worktree list",
            "git tag -l",
            "git rev-parse --abbrev-ref HEAD",
            "git -C src status",
            "echo '---'; git blame src/a.rs | head",
        ],
        true,
    );
}

#[test]
fn everything_else_goes_to_the_reviewer() {
    look_all(
        &[
            "cat /etc/passwd",
            "ls /",
            "ls ~",
            "ls ..",
            "cat ../private.txt",
            "cat link.txt",
            "cat \"$FILE\"",
            "cat $(ls)",
            "ls | xargs cat",
            "cat *.txt",
            "grep -rn x .",
            "ls > out.txt",
            "ls >> a.txt",
            "X=1 ls",
            "./ls",
            "/tmp/ls",
            "$LS src",
            "touch a.txt",
            "mkdir x",
            "cargo test",
            "python3 job.py",
            "rg --pre cat x",
            "rg --pre=cat x src",
            "rg x /etc",
            "grep -rn x /etc",
            "grep -f /etc/passwd a.txt",
            "grep --file=/etc/passwd a.txt",
            "grep --regexp=root /etc/passwd",
            "grep -eroot /etc/passwd",
            "rg -neroot /etc/passwd",
            "rg --files /etc",
            "jq -n env",
            "jq -n '$ENV.HOME'",
            "jq --slurpfile a /etc/passwd . data.json",
            "find . -exec cat {} +",
            "find . -delete",
            "find . -fprint out.txt",
            "find /etc -name x",
            "sort -o a.txt b.txt",
            "sort --output=a.txt b.txt",
            "uniq a.txt b.txt",
            "file -C a.txt",
            "sed -i '' 's/a/b/' a.txt",
            "sed -n 'w out.txt' a.txt",
            "sed 's/a/b/' a.txt",
            "awk '{print > \"out.txt\"}' a.txt",
            "awk 'BEGIN{system(\"touch x\")}'",
            "awk 'BEGIN{while((\"ls\"|getline x)>0) print x}'",
            "awk 'BEGIN{print ENVIRON[\"HOME\"]}'",
            "awk -f prog.awk a.txt",
            "git diff --ext-diff",
            "git diff --output=out.txt",
            "git log --output out.txt",
            "git diff --textconv",
            "git grep -O x",
            "git grep --open-files-in-pager=vi x",
            "git -C .. status",
            "git -C /etc status",
            "git -c core.pager=x log",
            "git diff --no-index a.txt /etc/passwd",
            "git show HEAD:.env",
            "git branch new",
            "git branch -D old",
            "git tag v1",
            "git stash",
            "git stash pop",
            "git worktree add x",
            "git remote add x y",
            "git commit -m x",
            "cd .. && ls",
            "cd \"$X\" && ls",
        ],
        false,
    );
}

#[test]
fn nothing_is_inside_a_place_that_is_not_known() {
    let steps = steps("cat a.txt", Some(&PathBuf::from("/project"))).unwrap();
    let nowhere = Place::default();
    let free = |steps: &[_]| only_looks(steps, &nowhere, &Printed::by(steps, &nowhere));
    assert!(!free(&steps));
    assert!(!free(&[]));
}
