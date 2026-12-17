//! A card is reviewed over its own seven-day window, which the review states,
//! so a saved inactive period keeps it instead of erasing the experiment.
//! This runs the real CLI offline.
use chrono::{Duration, Utc};
use refine_core::{infra::SqliteStore, session::EXPERIMENT_CARD_URL};
use rusqlite::{params, Connection};
use std::process::Command;
use tempfile::TempDir;

struct Fixture {
    home: TempDir,
    db: Connection,
}

impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("refine.db");
        drop(SqliteStore::open(&path).unwrap());
        let db = Connection::open(path).unwrap();
        let when = (Utc::now() - Duration::days(9)).to_rfc3339();
        db.execute(
            "INSERT INTO documents (id,title,raw_content,source,url,captured_at,created_at,updated_at)
             VALUES ('old-card','Old card','synthetic experiment','session-insights-experiment',?1,?2,?2,?2)",
            params![EXPERIMENT_CARD_URL, when],
        ).unwrap();
        Self { home, db }
    }

    fn seed_session(&self, days_ago: i64) {
        let when = (Utc::now() - Duration::days(days_ago)).to_rfc3339();
        self.db.execute(
            "INSERT INTO documents (id,title,raw_content,source,url,captured_at,created_at,updated_at)
             VALUES ('session','Synthetic session','test data','codex-session','test://session',?1,?1,?1)",
            [&when],
        ).unwrap();
        self.db
            .execute(
                "INSERT INTO items (id,item_type,title,summary,content,tags,created_at,updated_at,document_id)
             VALUES ('prior','observation','synthetic observation','test summary','test content','[]',?1,?1,'session')",
                [when],
            )
            .unwrap();
    }

    fn run(&self, args: &[&str], stub: bool) -> std::process::Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_refine"));
        cmd.env_clear()
            .env("HOME", self.home.path())
            .current_dir(self.home.path())
            .arg("--db")
            .arg(self.home.path().join("refine.db"))
            .arg("insights")
            .args(args);
        if stub {
            // No executable exists: a provider request cannot succeed.
            cmd.env("REFINE_LLM_COMMAND", self.home.path().join("must-not-run"));
        }
        cmd.output().unwrap()
    }

    fn has_card(&self) -> bool {
        self.db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM documents WHERE url=?1)",
                [EXPERIMENT_CARD_URL],
                |r| r.get(0),
            )
            .unwrap()
    }

    fn saved_reports(&self) -> i64 {
        self.db
            .query_row(
                "SELECT COUNT(*) FROM documents WHERE source='session-insights-v2'",
                [],
                |r| r.get(0),
            )
            .unwrap()
    }
}

#[test]
fn saved_inactive_prescription_keeps_the_card_for_its_own_window_review() {
    let f = Fixture::new();
    f.seed_session(9);
    let result = f.run(&["--period", "7", "--prescription"], true);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(f.saved_reports(), 1);
    assert!(
        f.has_card(),
        "an inactive period erased the experiment before its review"
    );
}

#[test]
fn failed_or_non_prescription_run_leaves_the_previous_experiment_alone() {
    let f = Fixture::new();
    let empty = f.run(&["--period", "7", "--prescription"], false);
    assert!(!empty.status.success());
    assert!(String::from_utf8_lossy(&empty.stderr).contains("NO_DATA"));
    assert_eq!(f.saved_reports(), 0);
    assert!(f.has_card());

    f.seed_session(9);
    let plain = f.run(&["--period", "7"], false);
    assert!(
        plain.status.success(),
        "{}",
        String::from_utf8_lossy(&plain.stderr)
    );
    assert_eq!(f.saved_reports(), 1);
    assert!(f.has_card());
}

#[test]
fn eligible_window_still_requires_a_model_and_preserves_the_card() {
    let f = Fixture::new();
    f.seed_session(1);
    let result = f.run(&["--period", "7", "--prescription"], false);
    assert!(!result.status.success());
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("LLM_UNAVAILABLE"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(f.saved_reports(), 0);
    assert!(f.has_card());
}

#[test]
fn an_unsaved_inactive_report_does_not_clear_the_card() {
    let f = Fixture::new();
    f.seed_session(9);
    f.db.execute_batch(
        "CREATE TRIGGER refuse_synthetic_report BEFORE INSERT ON documents
         WHEN NEW.source='session-insights-v2' BEGIN SELECT RAISE(ABORT,'test write failed'); END;",
    )
    .unwrap();
    let result = f.run(&["--period", "7", "--prescription"], false);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("保存报告失败"));
    assert_eq!(f.saved_reports(), 0);
    assert!(f.has_card());
}
