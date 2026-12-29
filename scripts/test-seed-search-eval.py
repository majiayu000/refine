#!/usr/bin/env python3
"""Offline CLI regression tests for publishing the synthetic evaluation database."""
from contextlib import closing
import json
import os
from pathlib import Path
import shutil
import sqlite3
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest


class SeedSearchEvalTest(unittest.TestCase):
    def setUp(self):
        fixture = TemporaryDirectory()
        self.addCleanup(fixture.cleanup)
        self.root = Path(fixture.name)
        self.cli = self.root / "scripts/seed_search_eval.py"
        self.corpus = self.root / "docs/eval/search_corpus.json"
        self.schema = self.root / "packages/core/src/infra/schema.sql"
        for path in (self.cli, self.corpus, self.schema):
            path.parent.mkdir(parents=True)
        shutil.copyfile(Path(__file__).with_name("seed_search_eval.py"), self.cli)
        self.schema.write_text("CREATE TABLE items(id TEXT PRIMARY KEY, item_type, title, "
                               "summary, content, tags, created_at, updated_at);")
        self.item = dict(id="one", item_type="knowledge", title="One",
                         summary="", content="", tags=[])
        self.corpus.write_text(json.dumps([self.item]))
        self.db = self.root / "evaluation.sqlite"

    def seed(self, *, env=None):
        return subprocess.run([sys.executable, str(self.cli), "--db", str(self.db)],
                              capture_output=True, text=True, env=env)

    def test_failed_seed_can_be_retried_at_the_same_destination(self):
        self.corpus.write_text(json.dumps([self.item, self.item]))
        failed = self.seed()
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("UNIQUE", failed.stderr)
        self.assertFalse(self.db.exists(), "a failed seed must not publish a partial database")

        self.corpus.write_text(json.dumps([self.item]))
        success = self.seed()
        self.assertEqual(success.returncode, 0, success.stderr)
        with closing(sqlite3.connect(self.db)) as conn:
            self.assertEqual(conn.execute("SELECT id FROM items").fetchall(), [("one",)])

    @unittest.skipUnless(os.name == "posix", "requires the POSIX C locale")
    def test_utf8_inputs_are_independent_of_process_locale(self):
        title = "灰度发布"
        self.item["title"] = title
        self.corpus.write_text(json.dumps([self.item], ensure_ascii=False), encoding="utf-8")
        with self.schema.open("a", encoding="utf-8") as schema:
            schema.write("\n-- 中文注释\n")
        env = {**os.environ, "LC_ALL": "C", "PYTHONCOERCECLOCALE": "0", "PYTHONUTF8": "0"}

        result = self.seed(env=env)
        self.assertEqual(result.returncode, 0, result.stderr)
        with closing(sqlite3.connect(self.db)) as conn:
            self.assertEqual(conn.execute("SELECT title FROM items").fetchone(), (title,))

    def test_schema_failure_does_not_publish_an_empty_database(self):
        self.schema.write_text("CREATE TABLE first_step(id); INVALID SQL;")
        failed = self.seed()
        self.assertNotEqual(failed.returncode, 0)
        self.assertFalse(self.db.exists())

    def test_existing_destination_is_never_overwritten(self):
        self.db.write_bytes(b"existing file")
        failed = self.seed()
        self.assertNotEqual(failed.returncode, 0)
        self.assertEqual(self.db.read_bytes(), b"existing file")


if __name__ == "__main__":
    unittest.main()
