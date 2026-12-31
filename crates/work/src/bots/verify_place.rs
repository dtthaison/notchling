use regex::Regex;
use std::sync::OnceLock;

const TOKENS: &str = concat!(
    r"(?s)//[^\n]*|/\*.*?\*/",
    r###"|\b[bc]?r"[^"]*"|\b[bc]?r#".*?"#|\b[bc]?r##".*?"##"###,
    r##"|"(?:\\.|[^"\\])*"|'(?:\\[^\n]{1,10}?|[^\\'])'"##,
    r"|\bfn\s+(?P<name>\w+)|[{}]"
);

fn tokens() -> Option<&'static Regex> {
    static CELL: OnceLock<Option<Regex>> = OnceLock::new();
    CELL.get_or_init(|| Regex::new(TOKENS).ok()).as_ref()
}

fn offset_of(source: &str, line: usize, column: usize) -> Option<usize> {
    let before = line.checked_sub(1)?;
    let start: usize = source
        .split_inclusive('\n')
        .take(before)
        .map(str::len)
        .sum();
    let text = source.split_inclusive('\n').nth(before)?;
    let (at, _) = text.char_indices().nth(column.checked_sub(1)?)?;
    Some(start + at)
}

fn directly_in(test: &str, source: &str, at: usize) -> bool {
    let Some(tokens) = tokens() else {
        return false;
    };
    let mut open: Vec<Option<&str>> = Vec::new();
    let mut named = None;
    for found in tokens.captures_iter(source) {
        let Some(whole) = found.get(0).filter(|whole| whole.start() < at) else {
            break;
        };
        match (found.name("name"), whole.as_str()) {
            (Some(name), _) => named = Some(name.as_str()),
            (None, "{") => open.push(named.take()),
            (None, "}") => {
                named = None;
                open.pop();
            }
            _ => {}
        }
    }
    let names: Vec<&str> = open.iter().flatten().copied().collect();
    open.first() == Some(&Some(test)) && names == [test]
}

fn unwraps(source: &str, at: usize) -> bool {
    let word = source[at..]
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
        .next()
        .and_then(|path| path.rsplit("::").next())
        .unwrap_or_default();
    matches!(word, "unwrap" | "expect")
}

fn last_panic<'a>(test: &str, output: &'a str) -> Option<&'a str> {
    let thread = regex::escape(test);
    let line = format!(r"(?m)^thread '{thread}' (?:\(\d+\) )?panicked at ");
    let at = Regex::new(&line).ok()?.find_iter(output).last()?.end();
    let rest = &output[at..];
    let end = ["\n\n", "\nnote: ", "\nfailures:", "\nstack backtrace:"]
        .iter()
        .filter_map(|mark| rest.find(mark))
        .min();
    Some(&rest[..end.unwrap_or(rest.len())])
}

fn place_in<'a>(file: &str, panic: &'a str) -> Option<(usize, usize)> {
    let mut numbers = panic.split_once(file)?.1.splitn(3, ':');
    let mut next = || {
        let digits: &'a str = numbers.next()?;
        let end = digits.find(|c: char| !c.is_ascii_digit());
        digits[..end.unwrap_or(digits.len())].parse().ok()
    };
    Some((next()?, next()?))
}

pub fn failed_in_set_up(test: &str, source: &str, output: &str) -> bool {
    let Some(panic) = last_panic(test, output) else {
        return true;
    };
    let file = format!("tests/{test}.rs:");
    if !panic.contains(&file) {
        return false;
    }
    let at = place_in(&file, panic).and_then(|(line, column)| offset_of(source, line, column));
    at.is_none_or(|at| !directly_in(test, source, at) || unwraps(source, at))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST: &str = "repro_issue_7";

    fn failed(source: &str, marked: &str) -> bool {
        let at = source.find(marked).unwrap();
        let line = source[..at].matches('\n').count() + 1;
        let start = source[..at].rfind('\n').map_or(0, |n| n + 1);
        let column = source[start..at].chars().count() + 1;
        let verdicts = ["", "(1212) "].map(|id| {
            let output = format!(
                "running 1 test\n\nthread '{TEST}' {id}panicked at tests/{TEST}.rs:{line}:{column}:\nsaid\nnote: run\n\nfailures:\n"
            );
            failed_in_set_up(TEST, source, &output)
        });
        assert_eq!(verdicts[0], verdicts[1]);
        verdicts[0]
    }

    #[test]
    fn an_assertion_in_the_tests_own_function_shows_the_bug() {
        for source in [
            "#[test]\nfn repro_issue_7() {\n    assert_eq!(1, 2);\n}\n",
            "fn set_up() -> [u8; 2] { [0; 2] }\n#[test]\nfn repro_issue_7() -> Result<(), String> {\n    for _ in set_up() { if true { assert_eq!(1, 2); } }\n    Ok(())\n}\n",
            "// fn odd() {\n/* { */ const A: char = '{'; const B: &str = \"} \\\" {\"; const C: &str = r#\"{ \"{\"#;\nfn life<'a>(x: &'a str) -> &'a str { x }\n#[test]\nfn repro_issue_7() {\n    let c = '\\''; let d = '\u{e9}'; assert_eq!(c, d);\n}\n",
            "#[test]\nfn repro_issue_7() {\n    let run = || { assert_eq!(1, 2); };\n    run();\n}\n",
        ] {
            assert!(!failed(source, "assert_eq!"), "{source}");
        }
        let said = "#[test]\nfn repro_issue_7() {\n    panic!(\"still there\");\n}\n";
        assert!(!failed(said, "panic!"));
    }

    #[test]
    fn an_assertion_outside_the_tests_own_function_is_set_up() {
        for source in [
            "fn set_up(ok: bool) {\n    assert!(ok);\n}\n#[test]\nfn repro_issue_7() {\n    set_up(false);\n}\n",
            "#[test]\nfn repro_issue_7() {\n    set_up(false);\n}\nfn set_up(ok: bool) {\n    assert!(ok);\n}\n",
            "#[test]\nfn repro_issue_7() {\n    fn set_up(ok: bool) {\n        assert!(ok);\n    }\n    set_up(false);\n}\n",
            "mod other {\n    pub fn repro_issue_7() {\n        assert!(false);\n    }\n}\n#[test]\nfn repro_issue_7() {\n    other::repro_issue_7();\n}\n",
        ] {
            assert!(failed(source, "assert!"), "{source}");
        }
    }

    #[test]
    fn an_unwrap_or_an_error_the_test_gives_back_is_set_up() {
        let source = "#[test]\nfn repro_issue_7() {\n    let a = open().unwrap();\n    let b = open().expect(\"b\");\n    let c = Option::unwrap_or_default(a);\n    let d = Result::unwrap(b);\n}\n";
        for marked in ["unwrap()", "expect(", "Result::unwrap("] {
            assert!(failed(source, marked), "{marked}");
        }
        let output = "Error: \"no file\"\ntest repro_issue_7 ... FAILED\n";
        assert!(failed_in_set_up(TEST, source, output));
    }

    #[test]
    fn an_error_the_test_expects_and_does_not_get_shows_the_bug() {
        for call in [
            "open().unwrap_err()",
            "open().expect_err(\"must fail\")",
            "open().unwrap_none()",
            "open().expect_none(\"must be gone\")",
            "Result::unwrap_err(open())",
        ] {
            let source = format!("#[test]\nfn repro_issue_7() {{\n    let e = {call};\n}}\n");
            let from = call.find("unwrap").or_else(|| call.find("expect"));
            assert!(!failed(&source, &call[from.unwrap()..]), "{call}");
            let helper = format!("fn set_up() {{\n    {call};\n}}\n#[test]\nfn repro_issue_7() {{\n    set_up();\n}}\n");
            assert!(failed(&helper, &call[from.unwrap()..]), "{call}");
        }
    }

    #[test]
    fn a_panic_of_the_code_under_test_is_not_set_up() {
        let output = "thread 'repro_issue_7' panicked at src/lib.rs:3:5:\ncalled `Option::unwrap()` on a `None` value\n\nstack: tests/repro_issue_7.rs:1:1\n";
        assert!(!failed_in_set_up(TEST, "", output));
    }

    #[test]
    fn a_place_the_source_does_not_hold_is_set_up() {
        let source = "#[test]\nfn repro_issue_7() {\n    assert_eq!(1, 2);\n}\n";
        for place in ["0:0", "3:0", "3:900", "90:5", "x:y", ""] {
            let output =
                format!("thread '{TEST}' panicked at crates/a/tests/{TEST}.rs:{place}:\nsaid\n");
            assert!(failed_in_set_up(TEST, source, &output), "{place}");
        }
        let older = format!("thread '{TEST}' panicked at 'assertion failed: x\n  left: 1', tests/{TEST}.rs:3:5\nnote: run\n");
        assert!(!failed_in_set_up(TEST, source, &older));
    }

    #[test]
    fn the_last_panic_of_the_test_counts() {
        let source = "fn set_up() {\n    assert!(false);\n}\n#[test]\nfn repro_issue_7() {\n    assert_eq!(1, 2);\n}\n";
        let at =
            |line: usize| format!("thread '{TEST}' panicked at tests/{TEST}.rs:{line}:5:\nx\n\n");
        let other = "thread 'main' panicked at tests/repro_issue_7.rs:2:5:\nx\n\n";
        assert!(!failed_in_set_up(
            TEST,
            source,
            &format!("{}{}{other}", at(2), at(6))
        ));
        assert!(failed_in_set_up(
            TEST,
            source,
            &format!("{}{}", at(6), at(2))
        ));
    }
}
