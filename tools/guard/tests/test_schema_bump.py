import unittest

from guard.changes import diff
from guard.schema import STORE, scan
from tests.helpers import commit, head_of, make_repo

BASE = (
    "const SCHEMA: i64 = 17;\n"
    "fn batch() {\n"
    "    CREATE TABLE IF NOT EXISTS a (id TEXT);\n"
    "    CREATE INDEX IF NOT EXISTS a_id ON a(id);\n"
    "}\n"
)


def reasons(head_text):
    repo = make_repo({STORE: BASE})
    base = head_of(repo)
    head = commit(repo, {STORE: head_text})
    return scan(diff(repo, base, head))


class SchemaBumpTests(unittest.TestCase):
    def test_new_table_without_a_new_number_is_a_reason(self):
        out = reasons(BASE.replace("}\n", "    CREATE TABLE IF NOT EXISTS b (id TEXT);\n}\n"))
        self.assertEqual(len(out), 1)
        self.assertTrue(out[0].startswith("GUARD-SCHEMA-BUMP:"))
        self.assertIn("CREATE TABLE IF NOT EXISTS b", out[0])

    def test_new_index_without_a_new_number_is_a_reason(self):
        out = reasons(BASE.replace("}\n", "    CREATE INDEX IF NOT EXISTS b_id ON b(id);\n}\n"))
        self.assertEqual(len(out), 1)

    def test_new_trigger_without_a_new_number_is_a_reason(self):
        out = reasons(BASE.replace("}\n", "    create trigger b_ai after insert on a begin select 1; end;\n}\n"))
        self.assertEqual(len(out), 1)

    def test_new_view_without_a_new_number_is_a_reason(self):
        out = reasons(BASE.replace("}\n", "    CREATE VIEW IF NOT EXISTS v AS SELECT id FROM a;\n}\n"))
        self.assertEqual(len(out), 1)

    def test_other_create_forms_are_a_reason(self):
        for line in ("CREATE UNIQUE INDEX b_id ON b(id);", "CREATE TEMP TABLE t (id TEXT);",
                     "CREATE TEMPORARY VIEW t AS SELECT 1;", "CREATE VIRTUAL TABLE f USING fts5(x);"):
            self.assertEqual(len(reasons(BASE.replace("}\n", f"    {line}\n}}\n"))), 1, line)

    def test_removed_table_without_a_new_number_is_a_reason(self):
        out = reasons(BASE.replace("    CREATE TABLE IF NOT EXISTS a (id TEXT);\n", ""))
        self.assertEqual(len(out), 1)

    def test_new_table_with_a_higher_number_is_fine(self):
        text = BASE.replace("= 17;", "= 18;").replace("}\n", "    CREATE TABLE IF NOT EXISTS b (id TEXT);\n}\n")
        self.assertEqual(reasons(text), [])

    def test_a_lower_number_is_a_reason(self):
        text = BASE.replace("= 17;", "= 16;").replace("}\n", "    CREATE TABLE IF NOT EXISTS b (id TEXT);\n}\n")
        self.assertEqual(len(reasons(text)), 1)

    def test_a_number_alone_is_fine(self):
        self.assertEqual(reasons(BASE.replace("= 17;", "= 18;")), [])

    def test_a_moved_create_line_is_fine(self):
        text = BASE.replace(
            "    CREATE TABLE IF NOT EXISTS a (id TEXT);\n    CREATE INDEX IF NOT EXISTS a_id ON a(id);\n",
            "    CREATE INDEX IF NOT EXISTS a_id ON a(id);\n    CREATE TABLE IF NOT EXISTS a (id TEXT);\n")
        self.assertEqual(reasons(text), [])

    def test_another_file_is_ignored(self):
        repo = make_repo({"crates/engine/src/other.rs": BASE})
        base = head_of(repo)
        head = commit(repo, {"crates/engine/src/other.rs": BASE + "CREATE TABLE b (id TEXT);\n"})
        self.assertEqual(scan(diff(repo, base, head)), [])
