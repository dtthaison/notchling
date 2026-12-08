import copy
import json
import unittest
from pathlib import Path

from guard import protocol_additive as pa
from tests.helpers import commit, git, make_repo

ROOT = Path(__file__).resolve().parents[3]

BASE = {
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "title": "x",
    "version": "1",
    "anyOf": [{"$ref": "#/$defs/PingRequest"}, {"$ref": "#/$defs/PingResponse"}],
    "$defs": {
        "State": {"type": "string", "description": "d", "enum": ["running", "done"]},
        "PingRequest": {
            "type": "object",
            "required": ["id", "op"],
            "properties": {"id": {"type": "integer"}, "op": {"const": "ping"}},
        },
        "PingResponse": {
            "type": "object",
            "required": ["time"],
            "properties": {
                "time": {"type": "number"},
                "state": {"$ref": "#/$defs/State"},
                "kind": {"oneOf": [{"type": "string"}, {"type": "integer"}]},
            },
        },
    },
}


def edited(edit):
    schema = copy.deepcopy(BASE)
    edit(schema)
    return schema


def problems(new):
    return pa.problems_between(BASE, new, "base")


class CompareTests(unittest.TestCase):
    def test_the_same_schema_passes(self):
        self.assertEqual(problems(copy.deepcopy(BASE)), [])

    def test_adding_a_property_an_enum_value_a_definition_and_a_variant_passes(self):
        def add(s):
            s["$defs"]["PingResponse"]["properties"]["extra"] = {"type": "string"}
            s["$defs"]["State"]["enum"].append("exited")
            s["$defs"]["PingResponse"]["properties"]["kind"]["oneOf"].insert(0, {"type": "boolean"})
            s["$defs"]["NewThing"] = {"type": "object", "required": ["a"], "properties": {"a": {"type": "string"}}}
            s["anyOf"].append({"$ref": "#/$defs/NewThing"})
        self.assertEqual(problems(edited(add)), [])

    def test_wording_and_version_changes_pass(self):
        def words(s):
            s["title"] = "y"
            s["version"] = "2"
            s["$defs"]["State"]["description"] = "something else"
        self.assertEqual(problems(edited(words)), [])

    def test_removing_a_property_fails(self):
        out = problems(edited(lambda s: s["$defs"]["PingResponse"]["properties"].pop("state")))
        self.assertEqual(len(out), 1)
        self.assertTrue(out[0].startswith("GUARD-PROTOCOL-ADDITIVE"))
        self.assertIn("/$defs/PingResponse/properties/state", out[0])

    def test_renaming_a_property_fails(self):
        def rename(s):
            props = s["$defs"]["PingResponse"]["properties"]
            props["clock"] = props.pop("time")
        out = problems(edited(rename))
        self.assertTrue(any("properties/time was removed" in p for p in out))

    def test_renaming_an_op_fails(self):
        def rename(s):
            s["$defs"]["PingRequest"]["properties"]["op"] = {"const": "pong"}
        out = problems(edited(rename))
        self.assertTrue(any("changed from" in p and "ping" in p for p in out))

    def test_changing_a_type_fails(self):
        def retype(s):
            s["$defs"]["PingResponse"]["properties"]["time"]["type"] = "string"
        out = problems(edited(retype))
        self.assertTrue(any("/time/type changed" in p for p in out))

    def test_removing_an_enum_value_fails(self):
        out = problems(edited(lambda s: s["$defs"]["State"]["enum"].remove("done")))
        self.assertTrue(any("lost" in p and "done" in p for p in out))

    def test_removing_a_definition_fails(self):
        out = problems(edited(lambda s: s["$defs"].pop("State")))
        self.assertTrue(any("/$defs/State was removed" in p for p in out))

    def test_removing_a_variant_fails(self):
        out = problems(edited(lambda s: s["$defs"]["PingResponse"]["properties"]["kind"]["oneOf"].pop()))
        self.assertTrue(out)

    def test_a_property_that_becomes_required_fails(self):
        out = problems(edited(lambda s: s["$defs"]["PingResponse"]["required"].append("state")))
        self.assertTrue(any("state became required" in p for p in out))

    def test_a_required_property_may_become_optional(self):
        out = problems(edited(lambda s: s["$defs"]["PingResponse"]["required"].remove("time")))
        self.assertEqual(out, [])


class RepoTests(unittest.TestCase):
    def files(self, schema, snapshot=None):
        return {
            str(pa.SCHEMA): json.dumps(schema, indent=1),
            str(pa.SNAPSHOT): json.dumps(pa.contract(BASE if snapshot is None else snapshot), indent=1),
        }

    def test_the_committed_schema_is_additive_over_its_snapshot(self):
        self.assertEqual(pa.check(ROOT, use_git=False), [])

    def test_a_removal_fails_against_the_snapshot_with_no_git(self):
        repo = make_repo(self.files(edited(lambda s: s["$defs"]["PingResponse"]["properties"].pop("state")), BASE))
        out = pa.check(repo, use_git=False)
        self.assertEqual(len(out), 1)
        self.assertIn(str(pa.SNAPSHOT), out[0])

    def test_a_removal_fails_against_the_merge_base_even_when_the_snapshot_was_edited(self):
        repo = make_repo(self.files(BASE))
        git(repo, "checkout", "-q", "-b", "agent/x")
        smaller = edited(lambda s: s["$defs"]["PingResponse"]["properties"].pop("state"))
        commit(repo, self.files(smaller, smaller))
        self.assertEqual(pa.check(repo, use_git=False), [])
        out = pa.check(repo)
        self.assertEqual(len(out), 1)
        self.assertIn("main", out[0])

    def test_an_addition_passes_both_ways(self):
        repo = make_repo(self.files(BASE))
        git(repo, "checkout", "-q", "-b", "agent/x")
        bigger = edited(lambda s: s["$defs"]["PingResponse"]["properties"].update({"extra": {"type": "string"}}))
        commit(repo, self.files(bigger))
        self.assertEqual(pa.check(repo), [])

    def test_a_missing_snapshot_fails_and_update_writes_it_only_for_an_additive_schema(self):
        repo = make_repo({str(pa.SCHEMA): json.dumps(BASE)})
        self.assertTrue(pa.check(repo, use_git=False)[0].startswith("GUARD-PROTOCOL-ADDITIVE"))
        self.assertEqual(pa.update(repo), [])
        self.assertEqual(pa.check(repo, use_git=False), [])
        smaller = edited(lambda s: s["$defs"].pop("State"))
        (repo / pa.SCHEMA).write_text(json.dumps(smaller))
        self.assertTrue(pa.update(repo))

    def test_a_repo_without_the_schema_passes(self):
        self.assertEqual(pa.check(make_repo({"a.txt": "x"})), [])


if __name__ == "__main__":
    unittest.main()
