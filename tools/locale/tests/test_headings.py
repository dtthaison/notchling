from __future__ import annotations

import unittest
from pathlib import Path

from ftl import parse

INBOX = Path(__file__).resolve().parents[3] / "locales" / "en" / "mac" / "inbox.ftl"


class InboxHeadingTests(unittest.TestCase):
    def test_the_heading_for_refused_presses_stands_over_those_strings_only(self):
        messages = parse(INBOX.read_text(encoding="utf-8"), str(INBOX)).messages
        under = [m.key for m in messages if (m.group or "").startswith("Why a press")]
        self.assertIn("inbox-refused-clean", under)
        others = [
            key
            for key in under
            if not key.startswith("inbox-refused-") and key != "inbox-disk-clean-asked"
        ]
        self.assertEqual(others, [])
