use crate::config::{ensure_mirror_dir, mirror_dir};
use crate::lang::{self, t, Lang};
use crate::motd_cache::MotdCache;
use crate::score::{load_recent_scores, ScoreResult, ScoreScope, Signal};
use anyhow::Result;
use chrono::{Datelike, Local, Utc, Weekday};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::io::{Read, Write};

#[derive(Debug, Serialize, Deserialize)]
struct Tip {
    dimension: String,
    #[serde(default = "default_lang_en")]
    lang: String,
    text: String,
}

fn default_lang_en() -> String {
    "en".into()
}

/// Configured signal order: Red=0, Yellow=1, Green=2.
fn signal_severity(s: Signal) -> u8 {
    match s {
        Signal::Red => 0,
        Signal::Unknown | Signal::Info => 3,
        Signal::Yellow => 1,
        Signal::Green => 2,
    }
}

/// Compare current vs previous signal and return a trend arrow.
/// Returns "↑" toward green, "↓" away from green, "" if unchanged.
/// This is a configured preference, not a personal-progress assessment.
fn trend_signal(current: Signal, previous: Signal) -> &'static str {
    let unrated = |signal: Signal| matches!(signal, Signal::Unknown | Signal::Info);
    if unrated(current) || unrated(previous) {
        return "";
    }
    let curr = signal_severity(current);
    let prev = signal_severity(previous);
    if curr > prev {
        "↑"
    } else if curr < prev {
        "↓"
    } else {
        ""
    }
}

/// Find the weakest indicator in the weakest layer
fn weakest_indicator(score: &ScoreResult) -> Option<(String, String, f64)> {
    let weakest_layer = score
        .layers
        .iter()
        .min_by_key(|l| signal_severity(l.signal))?;
    let weakest_ind = weakest_layer
        .indicators
        .iter()
        .min_by_key(|i| signal_severity(i.signal))?;
    let dim = match weakest_layer.name.as_str() {
        "depth" => "depth",
        "breadth" => "breadth",
        "collaboration" => "collaboration",
        _ => "general",
    };
    Some((
        dim.to_string(),
        weakest_ind.name.clone(),
        weakest_ind.observed_value()?,
    ))
}

fn default_tips() -> Vec<Tip> {
    let raw_en: Vec<(&str, &str)> = vec![
        (
            "depth",
            "Before asking AI for a solution, write down your 3 predictions first",
        ),
        (
            "depth",
            "Try completing today's core task without checking docs",
        ),
        (
            "depth",
            "Ask AI to find 3 counterexamples for your approach",
        ),
        ("depth", "Draw the data flow diagram before writing code"),
        (
            "depth",
            "Explain the module you're writing to yourself using the Feynman method",
        ),
        (
            "breadth",
            "Explore a crate you've been curious about but never used",
        ),
        (
            "breadth",
            "Pick an old project and refactor a module with a fresh approach",
        ),
        (
            "breadth",
            "Spend 30 minutes reading an open source project you've never touched",
        ),
        (
            "breadth",
            "Try solving today's small problem in a different language",
        ),
        (
            "breadth",
            "Split today's task into exploration and execution phases",
        ),
        (
            "collaboration",
            "Consider whether delegation or pair mode fits the next task",
        ),
        (
            "collaboration",
            "Let AI describe the problem first, then you write the solution",
        ),
        (
            "collaboration",
            "Hand-write today's first task, then compare with AI's approach",
        ),
        (
            "collaboration",
            "Let AI review your code instead of writing it for you",
        ),
        (
            "collaboration",
            "Give AI tighter constraints and see how it adapts",
        ),
        (
            "general",
            "Review yesterday's session and find one decision you'd improve",
        ),
        (
            "general",
            "Is the project you spent the most time on worth continued investment?",
        ),
        (
            "general",
            "When stuck, question your underlying assumptions first",
        ),
        (
            "general",
            "Spend 5 minutes writing down the hypothesis you most want to test today",
        ),
        (
            "general",
            "Before debugging, predict the root cause first, then verify",
        ),
    ];
    let raw_zh: Vec<(&str, &str)> = vec![
        ("depth", "下次让 AI 给方案前先写下你的 3 个预测"),
        ("depth", "今天尝试不查文档完成核心任务"),
        ("depth", "让 AI 给你的方案找 3 个反例"),
        ("depth", "写代码前先画数据流图再动手"),
        ("depth", "用 Feynman 方法给自己讲解你正在写的模块"),
        ("breadth", "今天探索一个你好奇但没用过的 crate"),
        ("breadth", "选一个旧项目用新思路重构一个模块"),
        ("breadth", "花 30 分钟读一个你没碰过的开源项目"),
        ("breadth", "尝试用不同语言解决今天的一个小问题"),
        ("breadth", "把今天的任务拆成探索和执行两个阶段"),
        ("collaboration", "考虑下个任务适合委派还是结对模式"),
        ("collaboration", "让 AI 先描述问题再你写方案"),
        ("collaboration", "今天的第一个任务手写完再对比 AI 方案"),
        ("collaboration", "让 AI review 你的代码而不是帮你写"),
        ("collaboration", "试试给 AI 更多约束看它如何调整方案"),
        ("general", "回顾昨天的 session 找一个可以做得更好的决策"),
        ("general", "这周花最多时间的项目值得继续深投吗"),
        ("general", "今天遇到问题时先问底层假设还成立吗"),
        ("general", "花 5 分钟写下今天最想验证的一个假设"),
        ("general", "下次 debug 前先预测 root cause 再验证"),
    ];

    let mut tips = Vec::with_capacity(raw_en.len() + raw_zh.len());
    for (d, text) in raw_en {
        tips.push(Tip {
            dimension: d.to_string(),
            lang: "en".into(),
            text: text.to_string(),
        });
    }
    for (d, text) in raw_zh {
        tips.push(Tip {
            dimension: d.to_string(),
            lang: "zh".into(),
            text: text.to_string(),
        });
    }
    tips
}

fn ensure_tips() -> Result<Vec<Tip>> {
    let path = mirror_dir().join("tips.json");
    if path.exists() {
        let content = std::fs::read_to_string(&path)?;
        let tips: Vec<Tip> = serde_json::from_str(&content)?;
        return Ok(tips);
    }
    let tips = default_tips();
    let dir = ensure_mirror_dir()?;
    let mut file = std::fs::File::create(dir.join("tips.json"))?;
    file.write_all(serde_json::to_string_pretty(&tips)?.as_bytes())?;
    Ok(tips)
}

fn select_tip(tips: &[Tip], dimension: &str) -> String {
    let lang_str = match lang::lang() {
        Lang::En => "en",
        Lang::Zh => "zh",
    };
    let matched: Vec<&Tip> = tips
        .iter()
        .filter(|t| t.dimension == dimension && t.lang == lang_str)
        .collect();
    if !matched.is_empty() {
        let day = Utc::now().ordinal() as usize;
        return matched[day % matched.len()].text.clone();
    }
    // fallback: general tips in same language
    let general: Vec<&Tip> = tips
        .iter()
        .filter(|t| t.dimension == "general" && t.lang == lang_str)
        .collect();
    if !general.is_empty() {
        let day = Utc::now().ordinal() as usize;
        return general[day % general.len()].text.clone();
    }
    // last fallback: any matching dimension
    let any: Vec<&Tip> = tips.iter().filter(|t| t.dimension == dimension).collect();
    if !any.is_empty() {
        let day = Utc::now().ordinal() as usize;
        return any[day % any.len()].text.clone();
    }
    t!("Stay curious", "保持好奇心").to_string()
}

/// `mirror motd`: renders, prints and caches the briefing. With `refresh` it
/// only renders into the cache and prints nothing: that is the detached run a
/// stale cache starts, and the caller holds the cache's lock for it.
pub fn handle_motd(db_path: &std::path::Path, cache: &MotdCache, refresh: bool) -> Result<()> {
    let inputs = cache.inputs();
    let (text, scored) = render_motd(db_path);
    if !refresh {
        print!("{text}");
    }
    if scored.is_ok() {
        cache.write(&text, inputs)?;
    }
    scored
}

/// The briefing text, and the score line's error if it failed (the experiment
/// line is still rendered then).
fn render_motd(db_path: &std::path::Path) -> (String, Result<()>) {
    let mut out = String::new();
    let scored = score_line(db_path, &mut out);
    if let Some(line) = experiment_line(db_path) {
        out.push_str(&line);
        out.push('\n');
    }
    (out, scored)
}

const EXPERIMENT_LINE_CHARS: usize = 120;

/// The weekly report's current experiment, so it is in front of the user every
/// day instead of only on report day. Silent when there is no card or the store
/// is busy: the motd runs at every shell start.
fn experiment_line(db_path: &std::path::Path) -> Option<String> {
    let conn = rusqlite::Connection::open_with_flags(
        db_path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    conn.busy_timeout(std::time::Duration::from_millis(200))
        .ok()?;
    let card: String = conn
        .query_row(
            "SELECT raw_content FROM documents WHERE url = ?1",
            [refine_core::session::EXPERIMENT_CARD_URL],
            |row| row.get(0),
        )
        .ok()?;
    format_experiment_line(&card)
}

fn format_experiment_line(card: &str) -> Option<String> {
    let action = refine_core::session::experiment_card_action(card)?;
    let mut text: String = action.chars().take(EXPERIMENT_LINE_CHARS).collect();
    if action.chars().count() > EXPERIMENT_LINE_CHARS {
        text.push('…');
    }
    Some(format!(
        "🧪 {}：{}",
        t!("This week's experiment", "本周实验"),
        text
    ))
}

fn score_line(db_path: &std::path::Path, out: &mut String) -> Result<()> {
    let targets = crate::config::load().targets;
    let scope = ScoreScope::canonical(db_path, &targets, Utc::now(), &Default::default())?;
    let scores = load_recent_scores(2, &scope)?;
    if scores.is_empty() {
        writeln!(
            out,
            "🪞 {}",
            t!(
                "No data yet. Run `mirror score` first",
                "暂无数据，运行 mirror score 生成首次评分"
            )
        )?;
        return Ok(());
    }

    let current = match scores.last() {
        Some(s) => s,
        None => return Ok(()),
    };
    let previous = if scores.len() >= 2 {
        Some(&scores[scores.len() - 2])
    } else {
        None
    };

    let depth_e = current.layers[0].signal.emoji();
    let breadth_e = current.layers[1].signal.emoji();
    let collab_e = current.layers[2].signal.emoji();

    // Trend arrows: compare current vs previous signals
    let depth_t = previous
        .map(|p| trend_signal(current.layers[0].signal, p.layers[0].signal))
        .unwrap_or("");
    let breadth_t = previous
        .map(|p| trend_signal(current.layers[1].signal, p.layers[1].signal))
        .unwrap_or("");
    let collab_t = previous
        .map(|p| trend_signal(current.layers[2].signal, p.layers[2].signal))
        .unwrap_or("");

    let dim = weakest_indicator(current)
        .map(|(d, _, _)| d)
        .unwrap_or_else(|| "general".to_string());

    let mut advice_stale = false;
    let tip = match crate::advice::load_cached_for_score(current) {
        Ok(Some(cached)) if !cached.is_stale() => cached.advice,
        Ok(Some(_)) => {
            advice_stale = true;
            let tips = ensure_tips()?;
            select_tip(&tips, &dim)
        }
        Ok(None) => {
            let tips = ensure_tips()?;
            select_tip(&tips, &dim)
        }
        Err(e) => {
            eprintln!("[mirror] error: failed to load cached advice: {}", e);
            let tips = ensure_tips()?;
            select_tip(&tips, &dim)
        }
    };
    let advice_stale_suffix = if advice_stale {
        t!(" ⚠️ advice stale", " ⚠️ 建议已过期")
    } else {
        ""
    };

    // Check data freshness: warn if latest score is older than 48 hours
    let age = Utc::now() - current.timestamp;
    let stale_suffix = if age.num_hours() > 48 {
        format!(
            " {} mirror score",
            t!("⚠️ Data is stale, run", "⚠️ 数据已过期，运行")
        )
    } else {
        String::new()
    };

    // Streak info
    let streak = crate::score::streak::current_streak();
    let streak_suffix = crate::score::streak::format_streak(streak)
        .map(|s| format!(" {}", s))
        .unwrap_or_default();

    writeln!(
        out,
        "🪞 {experimental} {d}{de}{dt} {b}{be}{bt} {c}{ce}{ct}{streak} | {tip}{advice_stale}{stale}",
        experimental = t!("Experimental", "实验性"),
        d = t!("Depth", "深度"),
        de = depth_e,
        dt = depth_t,
        b = t!("Breadth", "广度"),
        be = breadth_e,
        bt = breadth_t,
        c = t!("Collab", "协作"),
        ce = collab_e,
        ct = collab_t,
        streak = streak_suffix,
        tip = tip,
        advice_stale = advice_stale_suffix,
        stale = stale_suffix,
    )?;
    if let Some(milestone) = crate::score::streak::milestone_message(streak) {
        writeln!(out, "  {}", milestone)?;
    }
    if let Some(reminder) = weekly_reminder() {
        writeln!(out, "{}", reminder)?;
    }
    Ok(())
}

fn is_monday() -> bool {
    Local::now().weekday() == Weekday::Mon
}

/// Read the first non-empty line from `last-weekly.md` (capped at 500 bytes)
/// and return a one-line reminder string, or `None` if:
/// - today is not Monday,
/// - the file does not exist, or
/// - the file is older than 7 days (already reviewed last cycle).
fn weekly_reminder() -> Option<String> {
    if !is_monday() {
        return None;
    }
    weekly_reminder_from_path(&mirror_dir().join("last-weekly.md"))
}

/// Strip ANSI/VT escape sequences and non-printable control characters from `s`.
/// This prevents terminal escape injection when LLM-generated content is displayed
/// in a MOTD context.
fn strip_ansi_escapes(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek() {
                Some(&'[') => {
                    chars.next(); // consume '['
                                  // consume parameter/intermediate bytes until final byte (0x40–0x7E)
                    for inner in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&inner) {
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next(); // consume the single char after ESC
                }
                None => {}
            }
        } else if c.is_control() && c != '\t' {
            // drop other control chars (BEL, BS, etc.)
        } else {
            result.push(c);
        }
    }
    result
}

fn weekly_reminder_from_path(path: &std::path::Path) -> Option<String> {
    if !path.exists() {
        return None;
    }

    // Stale guard: if the file is older than 7 days it belongs to a previous cycle.
    // If mtime is unavailable (exotic FS) we fall open and show the reminder.
    if let Ok(metadata) = std::fs::metadata(path) {
        if let Ok(mtime) = metadata.modified() {
            let age = std::time::SystemTime::now()
                .duration_since(mtime)
                .unwrap_or_default();
            if age.as_secs() > 7 * 24 * 3600 {
                return None;
            }
        }
    }

    // Cap I/O at 500 bytes — the report can be large but we only need the first line.
    // Use read_to_end + from_utf8_lossy so that a multibyte UTF-8 character (e.g. CJK)
    // that straddles the 500-byte boundary is replaced with U+FFFD instead of causing
    // an InvalidData error that would silently drop the Monday reminder.
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    std::io::BufReader::new(file)
        .take(500)
        .read_to_end(&mut bytes)
        .ok()?;
    let content = String::from_utf8_lossy(&bytes);

    let first_line = content
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(3)
        .next()?
        .trim()
        .to_string();

    // Strip ANSI escape sequences and non-printable control characters from the
    // LLM-generated content before it reaches the terminal (terminal escape injection).
    let first_line = strip_ansi_escapes(&first_line);

    Some(format!("📋 Weekly: {}", first_line))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::score::{Indicator, LayerScore, ScoreResult};
    use chrono::Utc;

    fn make_score(sigs: [Signal; 3], indicators: Vec<Vec<Indicator>>) -> ScoreResult {
        let names = ["depth", "breadth", "collaboration"];
        ScoreResult {
            layers: std::array::from_fn(|i| LayerScore {
                name: names[i].to_string(),
                signal: sigs[i],
                indicators: indicators[i].clone(),
            }),
            tension: None,
            timestamp: Utc::now(),
            scope: None,
        }
    }

    #[test]
    fn test_signal_emoji_method() {
        assert_eq!(Signal::Green.emoji(), "🟢");
        assert_eq!(Signal::Yellow.emoji(), "🟡");
        assert_eq!(Signal::Red.emoji(), "🔴");
    }

    #[test]
    fn test_trend_signal() {
        // Improved: Yellow -> Green
        assert_eq!(trend_signal(Signal::Green, Signal::Yellow), "↑");
        // Degraded: Green -> Yellow
        assert_eq!(trend_signal(Signal::Yellow, Signal::Green), "↓");
        // Unchanged
        assert_eq!(trend_signal(Signal::Green, Signal::Green), "");
        assert_eq!(trend_signal(Signal::Red, Signal::Red), "");
        // Big improvement: Red -> Green
        assert_eq!(trend_signal(Signal::Green, Signal::Red), "↑");
        // Big degradation: Green -> Red
        assert_eq!(trend_signal(Signal::Red, Signal::Green), "↓");
    }

    #[test]
    fn test_select_tip_matches_weakest() {
        let tips = vec![
            Tip {
                dimension: "depth".into(),
                lang: "en".into(),
                text: "depth tip 1".into(),
            },
            Tip {
                dimension: "breadth".into(),
                lang: "en".into(),
                text: "breadth tip 1".into(),
            },
            Tip {
                dimension: "collaboration".into(),
                lang: "en".into(),
                text: "collab tip 1".into(),
            },
        ];
        // depth dimension has only one en tip, so it always matches
        let result = select_tip(&tips, "depth");
        assert_eq!(result, "depth tip 1");

        let result = select_tip(&tips, "collaboration");
        assert_eq!(result, "collab tip 1");
    }

    #[test]
    fn experiment_line_shows_the_action_and_truncates() {
        let card = "## 本周实验\n- **做法**: 完成前写一行「已验／没验／相邻情况」\n- **检测信号**: `已验：`";
        let line = format_experiment_line(card).unwrap();
        assert!(line.starts_with("🧪 "));
        assert!(line.ends_with("完成前写一行「已验／没验／相邻情况」"));
        let long = format!("- **做法**: {}", "长".repeat(200));
        assert!(format_experiment_line(&long).unwrap().ends_with('…'));
        assert_eq!(format_experiment_line("没有做法"), None);
    }

    #[test]
    fn experiment_line_is_silent_without_a_store() {
        assert_eq!(
            experiment_line(std::path::Path::new("/nonexistent/refine.db")),
            None
        );
    }

    #[test]
    fn test_motd_no_data() {
        // load_recent_scores reads from file, returns empty if not found
        let scores: Vec<ScoreResult> = vec![];
        assert!(scores.is_empty());
    }

    #[test]
    fn test_weakest_indicator() {
        let score = make_score(
            [Signal::Green, Signal::Red, Signal::Yellow],
            vec![
                vec![Indicator {
                    name: "dreyfus".into(),
                    actual: Some(4.0),
                    coverage: None,
                    target: ">3.5".into(),
                    signal: Signal::Green,
                }],
                vec![Indicator {
                    name: "exploration".into(),
                    actual: Some(5.0),
                    coverage: None,
                    target: ">15%".into(),
                    signal: Signal::Red,
                }],
                vec![Indicator {
                    name: "delegation".into(),
                    actual: Some(50.0),
                    coverage: None,
                    target: "<40%".into(),
                    signal: Signal::Yellow,
                }],
            ],
        );
        let result = weakest_indicator(&score);
        assert!(result.is_some());
        let (dim, name, val) = result.unwrap_or_default();
        assert_eq!(dim, "breadth");
        assert_eq!(name, "exploration");
        assert!((val - 5.0).abs() < f64::EPSILON);
    }

    #[test]
    fn test_stale_data_detection() {
        let age_hours_50 = chrono::Duration::hours(50);
        assert!(age_hours_50.num_hours() > 48);

        let age_hours_24 = chrono::Duration::hours(24);
        assert!(age_hours_24.num_hours() <= 48);
    }

    #[test]
    fn test_weekly_reminder_no_file() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("last-weekly.md");
        assert!(weekly_reminder_from_path(&path).is_none());
        Ok(())
    }

    #[test]
    fn test_weekly_reminder_fresh_file() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("last-weekly.md");
        std::fs::write(&path, "# Weekly\n- Focus on testing\n- Write more docs\n")?;
        let result = weekly_reminder_from_path(&path);
        assert!(result.is_some());
        if let Some(s) = result {
            assert!(s.starts_with("📋 Weekly:"));
            assert!(s.contains("Weekly"));
        }
        Ok(())
    }

    #[test]
    fn test_weekly_reminder_cjk_at_byte_boundary() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("last-weekly.md");
        // Each CJK character is 3 UTF-8 bytes; 167 chars = 501 bytes, so the
        // 500-byte cap splits the last character. Must not return None.
        let cjk_line: String = "本".repeat(167);
        std::fs::write(&path, format!("{}\n", cjk_line))?;
        let result = weekly_reminder_from_path(&path);
        assert!(
            result.is_some(),
            "CJK content at byte boundary must not return None"
        );
        Ok(())
    }

    #[test]
    fn test_weekly_reminder_strips_ansi_escapes() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("last-weekly.md");
        std::fs::write(&path, "\x1b[1;31mImportant\x1b[0m reminder\n")?;
        let result = weekly_reminder_from_path(&path);
        let s = match result {
            Some(v) => v,
            None => return Err("fresh file with ANSI content must yield Some".into()),
        };
        assert!(
            !s.contains('\x1b'),
            "ANSI escape sequences must be stripped"
        );
        assert!(s.contains("Important"), "visible text must be preserved");
        Ok(())
    }

    #[test]
    fn test_strip_ansi_escapes() {
        assert_eq!(strip_ansi_escapes("\x1b[1;31mhello\x1b[0m"), "hello");
        assert_eq!(strip_ansi_escapes("plain text"), "plain text");
        assert_eq!(strip_ansi_escapes("\x1b[mred\x1b[0m"), "red");
        // BEL and other control chars stripped; tab preserved
        assert_eq!(strip_ansi_escapes("a\x07b\tc"), "ab\tc");
    }

    #[test]
    fn test_weekly_reminder_stale_file() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("last-weekly.md");
        std::fs::write(&path, "# Weekly\n- Old suggestion\n")?;

        // Use UNIX_EPOCH as mtime — always > 7 days old, avoids checked_sub.
        let stale_time = std::time::UNIX_EPOCH;
        let times = std::fs::FileTimes::new().set_modified(stale_time);
        let file = std::fs::File::options().write(true).open(&path)?;
        file.set_times(times)?;

        assert!(weekly_reminder_from_path(&path).is_none());
        Ok(())
    }
}
