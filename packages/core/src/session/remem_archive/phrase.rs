use super::{load_one_session, load_remem_session_summaries, run_json, ProcessRunner, Runner};
use crate::session::{MessageRole, SessionMessage};
use anyhow::{ensure, Result};
use chrono::{DateTime, Local, Utc};
use serde::Deserialize;
use std::collections::BTreeMap;

const PAGE_SIZE: usize = 200;
/// Bound the scan so a phrase that matches everything cannot stall a report.
const MAX_ROWS: usize = 2_000;
const SAMPLE_COUNT: usize = 5;
const SAMPLE_CHARS: usize = 160;

/// Verbatim occurrences of a phrase in raw chat turns, counted by Remem rather
/// than inferred from LLM summaries. Raw search does not expose a complete
/// archive identity, so it cannot support a reliable cross-host session count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhraseHits {
    pub phrase: String,
    pub rows: usize,
    pub by_role: BTreeMap<String, usize>,
    /// True when the scan stopped at the row cap before Remem ran out of rows.
    pub truncated: bool,
    /// Short excerpts around the phrase, newest first, to tell real use from discussion.
    pub samples: Vec<String>,
    user_tasks: Vec<UserTask>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UserTask {
    project: String,
    session_id: String,
    message_id: i64,
}

impl PhraseHits {
    pub fn render(&self) -> String {
        let roles = self
            .by_role
            .iter()
            .map(|(role, count)| format!("{role} {count}"))
            .collect::<Vec<_>>()
            .join("，");
        let mut out = format!(
            "短语「{}」在观察期内的原始会话中出现 {}{} 行（{}）。跨宿主会话数无法可靠计算。",
            self.phrase,
            if self.truncated { "至少 " } else { "" },
            self.rows,
            if roles.is_empty() { "无" } else { &roles }
        );
        for sample in &self.samples {
            out.push_str(&format!("\n- {sample}"));
        }
        out
    }

    /// Reopen only exact, uniquely identified user hits. Nearby source turns
    /// and the latest replies are evidence for review, not an adoption verdict.
    pub fn task_contexts(&self, since: DateTime<Utc>, until: DateTime<Utc>) -> Result<Vec<String>> {
        if self.user_tasks.is_empty() {
            return Ok(Vec::new());
        }
        let summaries = load_remem_session_summaries()?;
        let mut contexts = Vec::new();
        for hit in &self.user_tasks {
            let mut matches = summaries.iter().filter(|session| {
                session.project == hit.project && session.session_id == hit.session_id
            });
            let Some(summary) = matches.next() else {
                continue;
            };
            if matches.next().is_some()
                || matches!(summary.session_mode.as_str(), "unattended" | "subagent")
            {
                continue;
            }
            let session_ref = summary.stable_document_url();
            let Ok(loaded) = load_one_session(&ProcessRunner, summary.clone()) else {
                continue;
            };
            if let Some(context) = task_context(
                loaded.session.facet_messages(),
                hit,
                &self.phrase,
                since,
                until,
            ) {
                contexts.push(format!("会话 {session_ref}\n{context}"));
            }
        }
        Ok(contexts)
    }
}

#[derive(Debug, Deserialize)]
struct SearchEnvelope {
    count: usize,
    has_more: bool,
    #[serde(default)]
    results: Vec<SearchRow>,
}

#[derive(Debug, Deserialize)]
struct SearchRow {
    id: i64,
    role: String,
    content: String,
    #[serde(default)]
    project: String,
    #[serde(default)]
    session_id: String,
}

/// Count exact phrase hits within `[since, until)`.
pub fn count_raw_phrase(
    phrase: &str,
    since: DateTime<Utc>,
    until: DateTime<Utc>,
) -> Result<PhraseHits> {
    count_raw_phrase_with_runner(&ProcessRunner, phrase, since, until)
}

fn count_raw_phrase_with_runner<R: Runner>(
    runner: &R,
    phrase: &str,
    since: DateTime<Utc>,
    until: DateTime<Utc>,
) -> Result<PhraseHits> {
    ensure!(!phrase.trim().is_empty(), "phrase to count is empty");
    // Remem uses inclusive, second-resolution bounds. Omit the issuance second
    // if the card was written partway through it.
    let since_epoch = since.timestamp() + i64::from(since.timestamp_subsec_nanos() != 0);
    let until_epoch = until.timestamp() - i64::from(until.timestamp_subsec_nanos() == 0);
    let mut rows = 0usize;
    let mut scanned = 0usize;
    let mut by_role = BTreeMap::new();
    let mut samples = Vec::new();
    let mut user_tasks = Vec::<UserTask>::new();
    let mut truncated = false;
    // Search tokenization can drop matches at punctuation; verify verbatim
    // below using the original phrase.
    let searchable = phrase.trim_matches(|c: char| !c.is_alphanumeric());
    let searchable = if searchable.is_empty() {
        phrase
    } else {
        searchable
    };
    loop {
        // A short page need not be the final one. Never ask for more rows
        // than can still contribute to this report.
        let limit = PAGE_SIZE.min(MAX_ROWS - scanned);
        let args = vec![
            "raw".to_string(),
            "search".to_string(),
            searchable.to_string(),
            "--since".to_string(),
            since_epoch.to_string(),
            "--until".to_string(),
            until_epoch.to_string(),
            "--limit".to_string(),
            limit.to_string(),
            "--offset".to_string(),
            scanned.to_string(),
            "--json".to_string(),
        ];
        let page: SearchEnvelope = run_json(runner, &args, "raw search")?;
        ensure!(
            page.count == page.results.len(),
            "raw search count mismatch: declared {}, received {}",
            page.count,
            page.results.len()
        );
        ensure!(
            page.count <= limit,
            "raw search returned {} rows for limit {}",
            page.count,
            limit
        );
        ensure!(
            !page.has_more || page.count > 0,
            "raw search returned an empty non-final page"
        );
        for row in &page.results {
            if !row.content.contains(phrase) {
                continue;
            }
            rows += 1;
            *by_role.entry(row.role.clone()).or_insert(0) += 1;
            if row.role == "user"
                && user_tasks.len() < 2
                && !row.project.is_empty()
                && !row.session_id.is_empty()
                && !user_tasks
                    .iter()
                    .any(|hit| hit.project == row.project && hit.session_id == row.session_id)
            {
                user_tasks.push(UserTask {
                    project: row.project.clone(),
                    session_id: row.session_id.clone(),
                    message_id: row.id,
                });
            }
            if samples.len() < SAMPLE_COUNT {
                samples.push(format!(
                    "[{}，原文 #{}] {}",
                    row.role,
                    row.id,
                    excerpt(&row.content, phrase)
                ));
            }
        }
        scanned += page.results.len();
        if !page.has_more {
            break;
        }
        if scanned >= MAX_ROWS {
            truncated = true;
            break;
        }
    }
    Ok(PhraseHits {
        phrase: phrase.to_string(),
        rows,
        by_role,
        truncated,
        samples,
        user_tasks,
    })
}

fn task_context<'a>(
    messages: impl Iterator<Item = &'a SessionMessage>,
    hit: &UserTask,
    phrase: &str,
    since: DateTime<Utc>,
    until: DateTime<Utc>,
) -> Option<String> {
    let messages: Vec<_> = messages
        .filter_map(|message| {
            let meta = message.provenance.as_ref()?;
            (message.role != MessageRole::System && (since..until).contains(&meta.event_time))
                .then_some((message, meta))
        })
        .collect();
    let index = messages.iter().position(|(message, meta)| {
        meta.id == hit.message_id
            && message.role == MessageRole::User
            && message.content.contains(phrase)
    })?;
    let end = (index + 6).min(messages.len());
    let tail: Vec<_> = messages[end..]
        .iter()
        .rev()
        .filter(|(message, _)| message.role == MessageRole::Assistant)
        .take(2)
        .collect();
    let mut context = String::new();
    for (message, meta) in messages[index.saturating_sub(1)..end]
        .iter()
        .chain(tail.into_iter().rev())
    {
        let text: String = message.content.chars().take(500).collect();
        context.push_str(&format!(
            "- {} {} 原文 #{} {}\n",
            meta.event_time.with_timezone(&Local).format("%m-%d %H:%M"),
            message.role.as_str(),
            meta.id,
            text.split_whitespace().collect::<Vec<_>>().join(" "),
        ));
    }
    Some(context)
}

fn excerpt(content: &str, phrase: &str) -> String {
    let chars: Vec<char> = content.chars().collect();
    let start = content
        .find(phrase)
        .map(|byte| content[..byte].chars().count())
        .unwrap_or(0)
        .saturating_sub(SAMPLE_CHARS / 4);
    let text: String = chars.iter().skip(start).take(SAMPLE_CHARS).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::super::CommandResult;
    use super::*;
    use chrono::TimeZone;
    use serde_json::{json, Value};
    use std::cell::RefCell;
    use std::collections::VecDeque;

    struct PagedRunner {
        pages: RefCell<VecDeque<Value>>,
        calls: RefCell<Vec<Vec<String>>>,
    }

    impl Runner for PagedRunner {
        fn run(&self, args: &[String]) -> Result<CommandResult> {
            self.calls.borrow_mut().push(args.to_vec());
            let page = self
                .pages
                .borrow_mut()
                .pop_front()
                .expect("unexpected call");
            Ok(CommandResult {
                success: true,
                code: Some(0),
                stdout: serde_json::to_vec(&page).unwrap(),
                stderr: Vec::new(),
            })
        }
    }

    fn row(session: &str, role: &str, content: &str) -> Value {
        json!({"id": 123, "session_id": session, "project": "/repo", "role": role, "content": content})
    }

    fn window() -> (DateTime<Utc>, DateTime<Utc>) {
        (
            Utc.with_ymd_and_hms(2026, 10, 26, 0, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2026, 11, 2, 0, 0, 0).unwrap(),
        )
    }

    #[test]
    fn counts_rows_and_roles_across_pages_without_claiming_session_count() {
        let runner = PagedRunner {
            pages: RefCell::new(VecDeque::from([
                json!({"count": 3, "has_more": true, "results": [
                    row("s1", "assistant", "已验：读回两个文件 没验：新会话"),
                    row("s1", "user", "记得写 已验："),
                    row("s1", "user", "已验: 与约定的逐字短语不同")
                ]}),
                json!({"count": 1, "has_more": false, "results": [
                    row("s2", "assistant", "已验：截图")
                ]}),
            ])),
            calls: RefCell::new(Vec::new()),
        };
        let (since, until) = window();
        let hits = count_raw_phrase_with_runner(&runner, "已验：", since, until).unwrap();
        assert_eq!(hits.rows, 3);
        assert_eq!(hits.by_role.get("assistant"), Some(&2));
        assert_eq!(hits.by_role.get("user"), Some(&1));
        assert!(!hits.truncated);
        assert_eq!(hits.user_tasks.len(), 1);
        assert_eq!(hits.user_tasks[0].session_id, "s1");
        let calls = runner.calls.borrow();
        assert_eq!(calls.len(), 2);
        assert_eq!(
            calls[1][calls[1].len() - 2],
            "3",
            "pagination advances over filtered rows as well"
        );
        assert!(calls[0].contains(&since.timestamp().to_string()));
        assert!(calls[0].contains(&(until.timestamp() - 1).to_string()));
        assert!(hits.render().contains("出现 3 行"));
        assert!(hits.render().contains("跨宿主会话数无法可靠计算"));
    }

    fn page(count: usize, has_more: bool) -> Value {
        let results = vec![row("s1", "user", "test"); count];
        json!({"count": count, "has_more": has_more, "results": results})
    }

    #[test]
    fn short_first_page_respects_remaining_budget_and_truncation() {
        for has_more in [false, true] {
            // 173 + 9 * 200 = 1,973 rows leave room for just 27 more.
            let mut pages = VecDeque::from([page(173, true)]);
            pages.extend((0..9).map(|_| page(200, true)));
            pages.push_back(page(27, has_more));
            let runner = PagedRunner {
                pages: RefCell::new(pages),
                calls: RefCell::new(Vec::new()),
            };
            let (since, until) = window();
            let hits = count_raw_phrase_with_runner(&runner, "test", since, until).unwrap();
            assert_eq!(hits.rows, MAX_ROWS);
            assert_eq!(hits.by_role.get("user"), Some(&MAX_ROWS));
            assert_eq!(hits.truncated, has_more);
            let calls = runner.calls.borrow();
            let last = calls.last().unwrap();
            assert!(last.windows(2).any(|pair| pair == ["--limit", "27"]));
            assert!(last.windows(2).any(|pair| pair == ["--offset", "1973"]));
        }
    }

    #[test]
    fn rejects_oversized_or_empty_nonfinal_pages() {
        for response in [page(PAGE_SIZE + 1, false), page(0, true)] {
            let runner = PagedRunner {
                pages: RefCell::new(VecDeque::from([response])),
                calls: RefCell::new(Vec::new()),
            };
            let (since, until) = window();
            assert!(count_raw_phrase_with_runner(&runner, "test", since, until).is_err());
            assert_eq!(runner.calls.borrow().len(), 1);
        }
    }

    #[test]
    fn task_context_reopens_the_user_turn_and_keeps_only_observed_replies() {
        use crate::session::MessageProvenance;
        let (since, until) = window();
        let messages = [
            SessionMessage {
                role: MessageRole::User,
                content: "验收口径：核对全部 12 项。".into(),
                provenance: Some(MessageProvenance {
                    id: 10,
                    event_time: since,
                }),
            },
            SessionMessage {
                role: MessageRole::Assistant,
                content: "已核对 12 项，有 2 项失败。".into(),
                provenance: Some(MessageProvenance {
                    id: 11,
                    event_time: since + chrono::Duration::minutes(20),
                }),
            },
            SessionMessage {
                role: MessageRole::Assistant,
                content: "观察期外才完成了修复。".into(),
                provenance: Some(MessageProvenance {
                    id: 12,
                    event_time: until,
                }),
            },
        ];
        let hit = UserTask {
            project: "/repo".into(),
            session_id: "s1".into(),
            message_id: 10,
        };
        let context = task_context(messages.iter(), &hit, "验收口径：", since, until).unwrap();
        assert!(context.contains("user 原文 #10"));
        assert!(context.contains("assistant 原文 #11"));
        assert!(!context.contains("原文 #12"));
        let assistant = UserTask {
            message_id: 11,
            ..hit
        };
        assert!(task_context(messages.iter(), &assistant, "核对", since, until).is_none());
    }

    #[test]
    fn no_hits_renders_zero() {
        let runner = PagedRunner {
            pages: RefCell::new(VecDeque::from([
                json!({"count": 0, "has_more": false, "results": []}),
            ])),
            calls: RefCell::new(Vec::new()),
        };
        let (since, until) = window();
        let hits = count_raw_phrase_with_runner(
            &runner,
            "已验：",
            since + chrono::Duration::milliseconds(500),
            until,
        )
        .unwrap();
        assert_eq!(hits.rows, 0);
        assert!(hits.render().contains("出现 0 行（无）"));
        assert!(runner.calls.borrow()[0].contains(&(since.timestamp() + 1).to_string()));
    }

    #[test]
    fn empty_phrase_is_rejected() {
        let runner = PagedRunner {
            pages: RefCell::new(VecDeque::new()),
            calls: RefCell::new(Vec::new()),
        };
        let (since, until) = window();
        assert!(count_raw_phrase_with_runner(&runner, "  ", since, until).is_err());
    }

    #[test]
    fn same_session_id_on_two_hosts_does_not_claim_one_session() {
        // The same complete selectors preserved by the archive summary tests.
        // raw search currently omits this identity, so do not infer a count.
        let mut first = row("s1", "assistant", "已验：截图");
        first["host"] = json!("codex-cli");
        first["source_root"] = json!("local");
        first["session_ref"] =
            json!("remem://raw-session/v2/636f6465782d636c69/6c6f63616c/2f7265706f/7331");
        let mut second = first.clone();
        second["host"] = json!("claude-code");
        second["session_ref"] =
            json!("remem://raw-session/v2/636c617564652d636f6465/6c6f63616c/2f7265706f/7331");
        let runner = PagedRunner {
            pages: RefCell::new(VecDeque::from([json!({
                "count": 3, "has_more": false, "results": [first.clone(), second, first]
            })])),
            calls: RefCell::new(Vec::new()),
        };
        let (since, until) = window();
        let hits = count_raw_phrase_with_runner(&runner, "已验：", since, until).unwrap();
        assert_eq!(hits.rows, 3);
        assert!(hits.render().contains("跨宿主会话数无法可靠计算"));
        assert!(!hits.render().contains("跨 1 个会话"));
    }

    /// Live smoke test against the local Remem archive: `cargo test -- --ignored live_remem`.
    #[test]
    #[ignore]
    fn live_remem_counts_a_phrase() {
        let until = Utc::now();
        let since = until - chrono::Duration::days(7);
        let hits = count_raw_phrase("已验：", since, until).expect("remem raw search");
        println!("{}", hits.render());
    }
}
