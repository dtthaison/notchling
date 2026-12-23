use super::super::path_glob;
use super::*;

const WORK: &str = r"\\?\C:\work\app[1]";

fn below(base: &str, written: &str) -> String {
    windows_glob(base, &windows_spec(written))
}

fn covers(spec: &str, path: &str) -> bool {
    let glob = path_glob(&below(WORK, spec), false).expect("a readable pattern");
    glob.is_match(windows_file(path))
}

#[test]
fn a_windows_path_reads_the_same_with_and_without_its_long_prefix() {
    for (written, read) in [
        (r"\\?\C:\work\src\a.rs", "C:/work/src/a.rs"),
        (r"C:\work\src\a.rs", "C:/work/src/a.rs"),
        ("C:/work/src/a.rs", "C:/work/src/a.rs"),
        (r"c:\work\a.rs", "C:/work/a.rs"),
        (r"\\?\UNC\files\team\a.rs", "//files/team/a.rs"),
        (r"\\files\team\a.rs", "//files/team/a.rs"),
    ] {
        assert_eq!(plain(written), read, "{written}");
    }
}

#[test]
fn a_rule_below_the_folder_matches_windows_paths() {
    let folder = r"C:\work\app[1]";
    for spec in ["src/**", r"src\**", "./src/**", r"C:\work\app[[]1]\src\**"] {
        for inside in [r"\src\a.rs", r"\src\deep\b.rs"] {
            assert!(covers(spec, &format!("{folder}{inside}")), "{spec}");
            assert!(covers(spec, &format!(r"\\?\{folder}{inside}")), "{spec}");
        }
        for outside in [r"\src2\a.rs", r"\srcs", r"\docs\src\a.rs"] {
            assert!(!covers(spec, &format!("{folder}{outside}")), "{spec}");
        }
        assert!(!covers(spec, r"C:\work\app1\src\a.rs"), "{spec}");
        assert!(!covers(spec, r"D:\work\app[1]\src\a.rs"), "{spec}");
    }
}

#[test]
fn a_star_covers_one_level_and_two_dots_leave_the_folder() {
    assert!(covers("*.txt", r"C:\work\app[1]\a.txt"));
    assert!(!covers("*.txt", r"C:\work\app[1]\deep\a.txt"));
    assert!(covers("../shared/*", r"C:\work\shared\a.txt"));
    assert!(covers("../../../../x", r"C:\x"), "never above the drive");
}

#[test]
fn a_rule_with_a_root_of_its_own_forgets_the_folder() {
    for (spec, text) in [
        (r"D:\secret\**", "D:/secret/**"),
        ("d:/secret", "D:/secret"),
        (r"\\?\D:\secret\**", "D:/secret/**"),
        ("//D:/secret/**", "D:/secret/**"),
        ("/d:/secret/**", "D:/secret/**"),
        ("//d/secret/**", "D:/secret/**"),
        ("//d", "D:/"),
        ("/secret/**", "C:/secret/**"),
        ("//files/team/**", "//files/team/**"),
        (r"\\files\team\x", "//files/team/x"),
        (r"\\d\share\**", "//d/share/**"),
    ] {
        assert_eq!(below(WORK, spec), text, "{spec}");
    }
    assert_eq!(below(r"\\files\team\app", "/x"), "//files/team/x");
    assert_eq!(below(r"\\files\team\app", "x"), "//files/team/app/x");
    assert_eq!(below(r"C:\Users\ann", ""), "C:/Users/ann");
    assert_eq!(below(r"\\?\C:\", "x"), "C:/x");
    assert_eq!(windows_spec(r"~\.ssh\**"), "~/.ssh/**");
}

#[test]
fn a_stream_of_a_file_counts_as_the_file() {
    assert!(covers("a.txt", r"C:\work\app[1]\a.txt::$DATA"));
    assert!(covers("a.txt", r"\\?\C:\work\app[1]\a.txt:hidden"));
    assert!(covers("d/**", r"c:\work\app[1]\d:s:$INDEX_ALLOCATION\a"));
    assert!(!covers("a.txt", r"C:\work\app[1]\b.txt:a.txt"));
    for (named, file) in [
        ("C:/work/a.txt:key", "C:/work/a.txt"),
        ("//files/team/d:s/*.txt", "//files/team/d/*.txt"),
        ("C:/", "C:/"),
    ] {
        assert_eq!(without_streams(named), file);
    }
}

#[test]
fn a_name_with_glob_characters_is_taken_as_written() {
    for name in ["app[1]", "{a}", "a]b", "[!x]"] {
        for windows in [true, false] {
            let glob = path_glob(&escape(name, windows), false).expect("readable");
            assert!(glob.is_match(name), "{name}");
            assert!(!glob.is_match("a1"), "{name}");
        }
    }
}
