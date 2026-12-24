use crate::shell_confined::Place;
use crate::shell_look_tests::{site, MARK};

#[test]
fn git_commands_that_only_tell_run_at_once() {
    site().all_free(&[
        "git status",
        "git status --short && git diff",
        "git status -sb --porcelain=v2",
        "git --no-pager log --oneline -5",
        "git log -n 3 --format='%h %s'",
        "git log --oneline --graph --all | head -20",
        "git log main..HEAD --stat",
        "git log --since='2 days ago' --author=x -- src",
        "git log -3 --name-only -- src/a.rs",
        "git reflog -5",
        "git diff",
        "git diff src",
        "git diff -- a.txt src/a.rs",
        "git diff -U10 a.txt",
        "git diff --stat HEAD~1",
        "git diff --name-only HEAD~1 -- src",
        "git diff --cached --name-status",
        "git diff HEAD -- a.txt",
        "git diff HEAD~1..HEAD -- src/a.rs",
        "git show HEAD:src/a.rs",
        "git show HEAD:src/a.rs v1:a.txt | head -5",
        "git show --stat",
        "git show --stat HEAD",
        "git show --name-only HEAD~1",
        "git show HEAD -- src/a.rs",
        "git branch",
        "git branch -a",
        "git branch -vv",
        "git branch --show-current",
        "git branch --list 'agent/*'",
        "git remote -v",
        "git remote",
        "git stash list",
        "git worktree list",
        "git tag",
        "git tag -l",
        "git tag -l 'v*'",
        "git rev-parse --abbrev-ref HEAD",
        "git rev-parse --show-toplevel",
        "git rev-parse HEAD",
        "git rev-list --count HEAD",
        "git merge-base HEAD main",
        "git describe --tags --always",
        "git shortlog -sn HEAD",
        "git ls-files",
        "git ls-files -m src",
        "git ls-tree -r --name-only HEAD",
        "git check-ignore -v .env",
        "git for-each-ref --format='%(refname)' refs/heads",
        "git -C src status",
        "git -C src log --oneline -3",
        "git blame src/a.rs | head",
        "git blame -L 1,5 src/a.rs",
    ]);
}

#[test]
fn git_commands_that_run_write_or_print_more_are_never_free() {
    site().none_free(&[
        "git",
        "git grep x",
        "git grep -lOrm .",
        "git grep -nOsh .",
        "git grep --open=sh x",
        "git grep -O x",
        "git grep --open-files-in-pager=vi x",
        "git log -p",
        "git log --patch -2",
        "git log -p -- a.txt",
        "git log -1 --format=%G?",
        "git log --show-signature",
        "git log -L 1,5:.env",
        "git log --output out.txt",
        "git log --outp=out.txt",
        "git show",
        "git show HEAD",
        "git show HEAD~1",
        "git show v1",
        "git show HEAD~1:old/server.pem",
        "git show HEAD:.env",
        "git show HEAD:src/../old/server.pem",
        "git show abcdef12",
        "git show --stat abcdef12",
        "git show ':/first'",
        "git show 'HEAD^{/first}'",
        "git diff HEAD~1",
        "git diff HEAD~1 HEAD",
        "git diff --cached",
        "git diff --stat -p HEAD~1",
        "git diff --stat -U3 HEAD~1",
        "git diff main -- src",
        "git diff --ext-diff",
        "git diff --output=out.txt",
        "git diff --textconv",
        "git diff --no-index a.txt /etc/passwd",
        "git diff a.txt ../private.txt",
        "git diff -O.env",
        "git blame .env",
        "git blame --contents .env a.txt",
        "git blame -S.env a.txt",
        "git blame HEAD~1 -- old/server.pem",
        "git blame src",
        "git cat-file -p HEAD",
        "git archive HEAD",
        "git -C .. status",
        "git -C /etc status",
        "git -C src -C .. status",
        "git -C 's*' status",
        "git --git-dir=x status",
        "git --work-tree=.. status",
        "git -c core.pager=x log",
        "git -p log",
        "git --paginate log",
        "git --exec-path=. status",
        "git branch new",
        "git branch -D old",
        "git branch -m a b",
        "git branch --edit-description",
        "git branch -u origin/main",
        "git tag v2",
        "git tag -d v1",
        "git tag -v v1",
        "git tag -F .env v2",
        "git stash",
        "git stash pop",
        "git stash show -p",
        "git stash drop",
        "git worktree add x",
        "git worktree prune",
        "git remote add x y",
        "git remote show origin",
        "git remote update",
        "git remote set-url origin x",
        "git reflog expire --all",
        "git reflog delete x",
        "git commit -m x",
        "git add a.txt",
        "git checkout -- a.txt",
        "git restore a.txt",
        "git reset --hard",
        "git clean -fd",
        "git fetch",
        "git config --list",
        "git config user.name x",
        "git bisect run sh",
        "git submodule foreach ls",
        "git hash-object -w a.txt",
        "git update-index --refresh",
        "git status src/*.nope --unknown",
    ]);
}

#[test]
fn a_secret_that_git_tracks_is_never_free_to_print() {
    let site = site();
    let secret = format!("TOKEN={MARK}\n");
    std::fs::write(site.folder.join("server.pem"), &secret).unwrap();
    site.all_free(&["git diff", "git status"]);
    site.git("add server.pem");
    site.none_free(&["git diff", "git diff --cached"]);
    site.all_free(&["git diff a.txt", "git diff --stat", "git diff -- a.txt"]);
    std::fs::remove_file(site.folder.join("server.pem")).unwrap();
    site.none_free(&["git diff", "git diff server.pem", "git diff -- server.pem"]);
}

#[test]
fn another_repository_in_the_project_is_not_the_users_own() {
    let site = site();
    std::fs::create_dir_all(site.folder.join("sub/deep")).unwrap();
    assert!(site.free("git -C sub/deep status"));
    std::fs::create_dir_all(site.folder.join("sub/.git")).unwrap();
    assert!(!site.free("git -C sub/deep status"));
    std::fs::remove_dir(site.folder.join("sub/.git")).unwrap();
    for name in ["HEAD", "objects", "refs"] {
        std::fs::create_dir_all(site.folder.join("sub").join(name)).unwrap();
    }
    assert!(!site.free("git -C sub/deep status"));
    assert!(!site.free("cd sub && git log --oneline"));
    assert!(site.free("git status"));
    assert!(site.free("git -C src status"));
}

#[test]
fn a_project_inside_a_bigger_repository_shows_only_its_own_part() {
    let mut site = site();
    let inner = site.folder.join("src");
    site.place = Place::new(&inner, &[], &[], None);
    site.folder = inner;
    for command in [
        "git status",
        "git log --oneline",
        "git diff .",
        "git diff a.rs",
    ] {
        assert!(site.free(command), "{command}");
    }
    site.none_free(&["git diff", "git show HEAD:a.txt", "git diff ../a.txt"]);
}

#[test]
fn a_project_without_git_has_no_free_git_commands() {
    let site = site();
    std::fs::remove_dir_all(site.folder.join(".git")).unwrap();
    site.none_free(&["git status", "git log", "git diff"]);
    std::fs::create_dir(site.folder.join(".git")).unwrap();
    site.none_free(&["git status", "git log", "git diff"]);
}
