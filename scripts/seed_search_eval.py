#!/usr/bin/env python3
"""Seed a new, isolated evaluation database. Refuses to replace any existing path."""
import argparse
from contextlib import closing
import json
import os
from pathlib import Path
import sqlite3
from tempfile import TemporaryDirectory


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--db", type=Path, required=True)
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    corpus = json.loads((repo / "docs/eval/search_corpus.json").read_text(encoding="utf-8"))
    # Build out of sight on the destination filesystem. Publish only a closed,
    # committed database; link() refuses to replace a path created by any caller.
    with TemporaryDirectory(prefix=".refine-eval-", dir=args.db.parent) as staging:
        staged = Path(staging) / "seed.db"
        staged.touch(mode=0o600, exist_ok=False)
        with closing(sqlite3.connect(staged)) as conn, conn:
            conn.executescript((repo / "packages/core/src/infra/schema.sql").read_text(encoding="utf-8"))
            for item in corpus:
                conn.execute(
                    "INSERT INTO items(id,item_type,title,summary,content,tags,created_at,updated_at) "
                    "VALUES(?,?,?,?,?,?,?,?)",
                    (item["id"], item["item_type"], item["title"], item["summary"], item["content"],
                     json.dumps(item["tags"]), "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"),
                )
        os.link(staged, args.db)
    print(f"Seeded {len(corpus)} synthetic items in {args.db}")


if __name__ == "__main__":
    main()
