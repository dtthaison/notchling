use super::*;

#[test]
fn quiet_redirects_go_and_everything_else_stays() {
    for (command, left) in [
        ("ls 2>/dev/null", "ls  "),
        ("ls 2>&1 | head", "ls   | head"),
        ("ls > /dev/null 2>&1", "ls    "),
        ("ls 1>/dev/null; pwd", "ls  ; pwd"),
        ("true &>/dev/null chmod x", "true &>/dev/null chmod x"),
        ("ls > out.txt", "ls > out.txt"),
        ("ls 2>/dev/null.txt", "ls 2>/dev/null.txt"),
        ("ls 2>/dev/null&& x", "ls 2>/dev/null&& x"),
        ("echo ' 2>&1 '", "echo ' 2>&1 '"),
        ("echo \\' 2>&1 '", "echo \\'   '"),
        ("cat < secret", "cat < secret"),
    ] {
        assert_eq!(without_quiet_redirects(command), left, "{command}");
    }
}
