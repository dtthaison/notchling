pub fn line_diff(golden: &str, now: &str) -> String {
    let a: Vec<&str> = golden.lines().collect();
    let b: Vec<&str> = now.lines().collect();
    let mut lcs = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let mut out = String::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
        } else if j == b.len() || (i < a.len() && lcs[i + 1][j] >= lcs[i][j + 1]) {
            out.push_str(&format!("- {}: {}\n", i + 1, a[i]));
            i += 1;
        } else {
            out.push_str(&format!("+ {}: {}\n", j + 1, b[j]));
            j += 1;
        }
    }
    if out.is_empty() && golden != now {
        out.push_str("only the trailing newline or line endings differ\n");
    }
    out
}

pub fn assert_golden(name: &str, golden: &str, now: &str) {
    if golden == now {
        return;
    }
    panic!(
        "{name} changed; run with UPDATE_GOLDEN=1 only if intended\n\
         lines marked - are GOLDEN, lines marked + are now:\n{}",
        line_diff(golden, now)
    );
}

#[test]
fn a_line_diff_names_each_changed_line() {
    assert_eq!(line_diff("a\nb\nc\n", "a\nb\nc\n"), "");
    assert_eq!(line_diff("a\nb\nc\n", "a\nx\nc\n"), "- 2: b\n+ 2: x\n");
    assert_eq!(line_diff("a\nc\n", "a\nb\nc\n"), "+ 2: b\n");
    assert_eq!(line_diff("a\nb\nc\n", "a\nc\n"), "- 2: b\n");
    assert!(line_diff("a\n", "a\r\n").contains("a"));
    assert!(line_diff("a", "a\n").contains("trailing newline"));
}
