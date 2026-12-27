import tempfile
import unittest
from collections import Counter
from pathlib import Path
from unittest import mock

from guard import lint, mistakes, source

PATH = "crates/app/src/once.rs"
TEXT = (
    'use std::os::unix::fs::PermissionsExt;\n'
    'fn read(rx: Receiver<u8>) { let a = rx.recv(); println!("Codex {a:?}"); }\n'
    'fn write(home: &Path) { std::fs::write(home.join(".claude.json"), "{}").unwrap(); }\n'
    'fn tool(t: Tool) -> u8 { match t { Tool::Codex => 1, _ => 0 } } // trailing\n'
    'fn forge() { Command::new("gh"); let p = PathBuf::from("/tmp/x"); }\n'
    'const STATE: &str = "state.json";\n'
    '#[cfg(test)]\n'
    'mod tests {\n'
    '    #[test]\n'
    '    fn holds() { assert_eq!("a", "a"); }\n'
    '}\n'
)


class StripOnceTests(unittest.TestCase):
    def test_all_rules_together_strip_a_file_once_for_each_way(self):
        source._scanned.cache_clear()
        mistakes._code_lines.cache_clear()
        scans = Counter()
        real = source._Scan.__init__

        def counted(scan, ext, line):
            scans[line] += 1
            real(scan, ext, line)

        with tempfile.TemporaryDirectory() as temp:
            file = Path(temp) / PATH
            file.parent.mkdir(parents=True)
            file.write_text(TEXT, encoding="utf-8")
            with mock.patch.object(source._Scan, "__init__", counted):
                found = lint.run(Path(temp), [PATH])

        self.assertGreater(len({v.rule for v in found}), 5)
        self.assertGreater(len(scans), 5)
        self.assertEqual({line: n for line, n in scans.items() if n > 1}, {})
        self.assertEqual(mistakes._code_lines.cache_info().misses, 1)
        self.assertGreater(source._scanned.cache_info().hits, 0)
        self.assertGreater(mistakes._code_lines.cache_info().hits, 0)

    def test_a_changed_list_is_stripped_again(self):
        lines = ['let a = "one";']
        self.assertEqual(mistakes.code_lines(PATH, lines)[0], ['let a = "   ";'])
        lines[0] = 'let a = two; // x'
        self.assertEqual(mistakes.code_lines(PATH, lines)[0], ['let a = two;     '])

    def test_a_returned_list_can_be_changed_without_changing_the_next(self):
        lines = ['let b = "one";']
        mistakes.code_lines(PATH, lines)[0].clear()
        self.assertEqual(mistakes.code_lines(PATH, lines)[0], ['let b = "   ";'])


if __name__ == "__main__":
    unittest.main()
