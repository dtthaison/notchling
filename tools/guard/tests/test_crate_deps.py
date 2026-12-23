import re
import unittest
from pathlib import Path
from typing import List

ROOT = Path(__file__).resolve().parents[3]

NORMAL_TABLE = re.compile(r"^\[(?:target\..+\.)?dependencies\]\s*$")
ANY_TABLE = re.compile(r"^\[")
DEPENDENCY = re.compile(r"^\s*([A-Za-z0-9_-]+)\s*(?:=|\.)")

FORBIDDEN = {
    "core": ["notchling-engine", "notchling-transcript", "rustls", "image", "regex"],
    "transcript": ["notchling-engine", "notchling-bridge", "notchling-cluster", "p12"],
    "ptyhost": ["notchling-engine"],
    "engine": ["notchling-bridge", "notchling-cluster", "p12"],
    "app": ["notchling-bridge", "p12"],
    "agent": ["notchling-bridge", "notchling-cluster"],
    "work": ["notchling-cluster"],
    "notchlingd-core": ["notchling-notchlingd-bots", "notchling-notchlingd"],
    "notchlingd-bots": ["notchling-notchlingd"],
    "term": ["notchling-engine", "notchling-locale", "notchling-events", "notchling-work"],
}


def normal_dependencies(manifest: str) -> List[str]:
    names: List[str] = []
    inside = False
    for line in manifest.splitlines():
        stripped = line.strip()
        if ANY_TABLE.match(stripped):
            inside = bool(NORMAL_TABLE.match(stripped))
            continue
        if inside:
            found = DEPENDENCY.match(line)
            if found:
                names.append(found.group(1))
    return names


class CrateDependencyTests(unittest.TestCase):
    def test_the_reader_skips_dev_and_build_tables(self):
        text = (
            '[dependencies]\nserde.workspace = true\n'
            "[target.'cfg(unix)'.dependencies]\nlibc.workspace = true\n"
            '[dev-dependencies]\nnotchling-engine = { path = "../engine" }\n'
            '[build-dependencies]\ncc = "1"\n'
        )
        self.assertEqual(normal_dependencies(text), ["serde", "libc"])

    def test_the_reader_sees_an_engine_dependency(self):
        text = '[dependencies]\nnotchling-engine = { path = "../engine" }\n'
        self.assertEqual(normal_dependencies(text), ["notchling-engine"])

    def test_forbidden_dependencies_are_absent(self):
        for crate, forbidden in FORBIDDEN.items():
            manifest = (ROOT / "crates" / crate / "Cargo.toml").read_text(encoding="utf-8")
            names = normal_dependencies(manifest)
            self.assertTrue(names, crate)
            for name in forbidden:
                self.assertNotIn(name, names, f"crates/{crate} must not depend on {name}")


if __name__ == "__main__":
    unittest.main()
