use std::path::Path;
use std::process::Command;

const IDS: [&str; 2] = [
    "01234567-89ab-4cde-8f01-23456789abcd",
    "01234567-89ab-4cde-8f01-23456789abce",
];

fn run_cli(home: &Path, args: &[&str]) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_refine"))
        .env_clear()
        .env("HOME", home)
        .current_dir(home)
        .arg("--db")
        .arg(home.join("refine.db"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn seed(home: &Path) {
    run_cli(home, &["list"]);
    let conn = rusqlite::Connection::open(home.join("refine.db")).unwrap();
    for id in IDS {
        conn.execute(
            "INSERT INTO documents
             (id, title, raw_content, source, url, captured_at, created_at, updated_at)
             VALUES (?1, 'copyable document', 'synthetic document body', 'test', ?2,
                     '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            rusqlite::params![id, format!("https://example.invalid/{id}")],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO items
             (id, item_type, title, summary, content, tags, created_at, updated_at, document_id)
             VALUES (?1, 'knowledge', 'copyable item', 'synthetic summary', 'synthetic item body',
                     '[]', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', ?1)",
            [id],
        )
        .unwrap();
    }
}

#[test]
fn item_list_and_search_ids_round_trip_through_show() {
    let temp = tempfile::tempdir().unwrap();
    seed(temp.path());
    for args in [&["list"][..], &["search", "copyable"][..]] {
        let output = run_cli(temp.path(), args);
        let ids: Vec<_> = output
            .lines()
            .filter(|line| line.starts_with("[Knowledge] "))
            .map(|line| line.split_whitespace().nth(1).unwrap())
            .collect();
        assert_eq!(ids.len(), IDS.len(), "{output}");
        for id in IDS {
            assert!(ids.contains(&id), "missing complete ID {id}: {output}");
        }
        for id in ids {
            let detail = run_cli(temp.path(), &["show", id]);
            assert!(detail.contains(&format!("ID: {id}\n")), "{detail}");
            assert!(detail.contains("synthetic item body"), "{detail}");
        }
    }
}

#[test]
fn document_list_and_search_ids_round_trip_through_doc_show() {
    let temp = tempfile::tempdir().unwrap();
    seed(temp.path());
    for args in [&["docs"][..], &["doc-search", "copyable"][..]] {
        let output = run_cli(temp.path(), args);
        let ids: Vec<_> = output
            .lines()
            .filter_map(|line| line.split_once(" | ").map(|(id, _)| id.trim()))
            .collect();
        assert_eq!(ids.len(), IDS.len(), "{output}");
        for id in IDS {
            assert!(ids.contains(&id), "missing complete ID {id}: {output}");
        }
        for id in ids {
            let detail = run_cli(temp.path(), &["doc-show", id]);
            assert!(detail.contains(&format!("ID: {id}\n")), "{detail}");
            assert!(detail.contains("synthetic document body"), "{detail}");
        }
    }
}

#[test]
fn item_detail_reveals_its_own_document_reference() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    seed(home);
    let conn = rusqlite::Connection::open(home.join("refine.db")).unwrap();
    conn.execute("UPDATE items SET document_id=?2 WHERE id=?1", IDS)
        .unwrap();
    conn.execute("UPDATE items SET document_id=NULL WHERE id=?1", [IDS[1]])
        .unwrap();
    drop(conn);

    let detail = run_cli(home, &["show", IDS[0]]);
    let source = detail
        .lines()
        .find_map(|line| line.strip_prefix("来源文档 ID: "))
        .expect("missing source document ID");
    assert_eq!(source, IDS[1]);
    let doc = run_cli(home, &["doc-show", source]);
    assert!(doc.lines().any(|l| l.strip_prefix("ID: ") == Some(source)));
    assert!(doc.contains("synthetic document body"));

    let unlinked = run_cli(home, &["show", IDS[1]]);
    assert!(unlinked.lines().any(|l| l == "来源文档 ID: 未关联"));
}

#[test]
fn zero_limit_reports_match_counts_without_listing_records() {
    let temp = tempfile::tempdir().unwrap();
    seed(temp.path());
    for (args, expected) in [
        (
            &["search", "copyable", "--limit", "0"][..],
            "找到 2 条结果:",
        ),
        (&["docs", "--limit", "0"][..], "共 2 篇文档:"),
        (
            &["doc-search", "copyable", "--limit", "0"][..],
            "找到 2 篇匹配文档:",
        ),
    ] {
        assert_eq!(run_cli(temp.path(), args).trim(), expected);
    }
}
