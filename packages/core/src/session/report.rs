//! 报告合并与最终 prompt 生成
//!
//! 将 10 路 LLM 分析结果合并为最终报告

use super::attribution::ATTRIBUTION_RULES;
use super::clustering::{DataQualityStats, GlobalStats};
use serde::{Deserialize, Serialize};

const MAX_FINAL_CONTEXT: usize = 30_000;
const ROUTE_TRUNCATION_MARKER: &str = "\n... (route 按公平预算截断)";
const SECTION_TRUNCATION_MARKER: &str = "\n... (section 按总预算截断)";

/// 单路分析结果
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteResult {
    pub route_id: usize,
    pub route_title: String,
    pub content: String,
}

/// 合并所有路由结果为结构化文本
pub fn merge_route_results(results: &[RouteResult]) -> String {
    let mut out = String::new();
    let mut sorted = results.to_vec();
    sorted.sort_by_key(|r| r.route_id);

    for r in &sorted {
        out.push_str(&format!("## {}\n\n", r.route_title));
        out.push_str(&r.content);
        out.push_str("\n\n---\n\n");
    }
    out
}

/// Merge route outputs under a Unicode-character budget without starving
/// routes with larger ids. Every route receives the same content allocation,
/// and the starting route rotates with the cohort-derived seed.
pub fn merge_route_results_with_budget(
    results: &[RouteResult],
    max_chars: usize,
    rotation_seed: usize,
) -> String {
    if results.is_empty() || max_chars == 0 {
        return String::new();
    }

    let mut sorted = results.to_vec();
    sorted.sort_by_key(|route| route.route_id);
    let rotation = rotation_seed % sorted.len();
    sorted.rotate_left(rotation);

    let separator = "\n\n---\n\n";
    let overhead: usize = sorted
        .iter()
        .map(|route| {
            format!("## {}\n\n", route.route_title).chars().count()
                + separator.chars().count()
                + ROUTE_TRUNCATION_MARKER.chars().count()
        })
        .sum();
    let per_route = max_chars.saturating_sub(overhead) / sorted.len();
    let mut output = String::new();
    for route in sorted {
        output.push_str(&format!("## {}\n\n", route.route_title));
        let content_chars = route.content.chars().count();
        output.extend(route.content.chars().take(per_route));
        if content_chars > per_route {
            output.push_str(ROUTE_TRUNCATION_MARKER);
        }
        output.push_str(separator);
    }
    output.chars().take(max_chars).collect()
}

/// 格式化全局统计摘要
pub fn format_global_stats(stats: &GlobalStats) -> String {
    let mut out = format!(
        "总会话: {} | 总决策: {} | 总Bug修复: {} | 总结构化观测: {} | 项目数: {}\n",
        stats.total_sessions,
        stats.total_decisions,
        stats.total_bugfixes,
        stats.total_summaries,
        stats.project_ranking.len(),
    );

    out.push_str("\n认知水平分布: ");
    let mut levels: Vec<_> = stats.cognitive_levels.iter().collect();
    levels.sort_by(|a, b| b.1.cmp(a.1));
    let level_strs: Vec<String> = levels
        .iter()
        .map(|(k, v)| format!("{}({})", k, v))
        .collect();
    out.push_str(&level_strs.join(", "));

    out.push_str("\n协作模式分布: ");
    let mut modes: Vec<_> = stats.collaboration_modes.iter().collect();
    modes.sort_by(|a, b| b.1.cmp(a.1));
    let mode_strs: Vec<String> = modes.iter().map(|(k, v)| format!("{}({})", k, v)).collect();
    out.push_str(&mode_strs.join(", "));

    out.push_str("\n\nTop 10 项目: ");
    let top: Vec<String> = stats
        .project_ranking
        .iter()
        .take(10)
        .map(|(name, count)| format!("{}({})", name, count))
        .collect();
    out.push_str(&top.join(", "));

    out
}

/// Visible cohort metadata shared by prompts and persisted reports.
pub fn format_data_quality_stats(quality: &DataQualityStats) -> String {
    format!(
        "状态: {} | 输入观测: {} | 已关联: {} ({:.1}%) | 脱链排除: {} | 模式排除: {} | 来源排除: {} | 待核对修订排除: {} | 合格 cohort: {} | 项目别名歧义: {} 条观测 / {} 个别名",
        quality.status_label(),
        quality.input_observations,
        quality.linked_observations,
        quality.linked_ratio() * 100.0,
        quality.detached_observations,
        quality.mode_excluded_observations,
        quality.source_excluded_observations,
        quality.curation_excluded_observations,
        quality.eligible_observations,
        quality.ambiguous_project_alias_observations,
        quality.ambiguous_project_aliases,
    )
}

/// Deterministic coverage of the analysed windows: when the report was made,
/// which event time and sources it covers, and whether ingest was complete.
/// `trend_comparable` is false when the two windows' coverage differs too much
/// for any rise/fall conclusion.
#[derive(Debug, Clone, Copy)]
pub struct CoverageNote<'a> {
    pub summary: &'a str,
    pub trend_comparable: bool,
}

/// 构建最终报告的 LLM prompt
pub fn build_final_prompt(
    combined_analysis: &str,
    stats: &GlobalStats,
    quality: &DataQualityStats,
    with_prescription: bool,
) -> String {
    build_final_prompt_with_delta_and_budget(
        combined_analysis,
        stats,
        quality,
        None,
        None,
        None,
        with_prescription,
        MAX_FINAL_CONTEXT,
    )
}

/// Build a delta-first final prompt. `delta_summary` is deterministic evidence
/// computed from two equivalent event-time windows, not an LLM inference.
pub fn build_final_prompt_with_delta(
    combined_analysis: &str,
    stats: &GlobalStats,
    quality: &DataQualityStats,
    delta_summary: Option<&str>,
    coverage: Option<CoverageNote<'_>>,
    previous_card: Option<&str>,
    with_prescription: bool,
) -> String {
    build_final_prompt_with_delta_and_budget(
        combined_analysis,
        stats,
        quality,
        delta_summary,
        coverage,
        previous_card,
        with_prescription,
        MAX_FINAL_CONTEXT,
    )
}

/// Every prompt section shares one strict Unicode-character budget. Static
/// headings, separators, quality text, templates, and truncation markers are
/// accounted before allocating the remaining budget to dynamic evidence.
///
/// `previous_card` is last week's hypothesis + experiment (see
/// [`extract_experiment_card`]); the prescription section reviews it before
/// proposing this week's card.
#[allow(clippy::too_many_arguments)]
pub fn build_final_prompt_with_delta_and_budget(
    combined_analysis: &str,
    stats: &GlobalStats,
    quality: &DataQualityStats,
    delta_summary: Option<&str>,
    coverage: Option<CoverageNote<'_>>,
    previous_card: Option<&str>,
    with_prescription: bool,
    max_chars: usize,
) -> String {
    let stats_summary = format_global_stats(stats);
    let quality_summary = format_data_quality_stats(quality);
    let trend_guard = if quality.is_degraded() {
        "数据质量为 DEGRADED。脱链、非 Session 来源或待核对人工修订已从全部统计和证据中排除；不得据此输出跨期趋势、增减或改善/退化结论。"
    } else {
        "当前输入是单一窗口聚合；只有各维度分析提供显式时序证据时，才可输出趋势结论。"
    };
    let coverage_guard = match coverage {
        Some(note) if !note.trend_comparable => "前后两期覆盖不可比：不得输出任何认知、能力或习惯的升降、改善或退化结论；只写“本周表现”，并在本期变化中写明覆盖差异。",
        Some(_) => "覆盖可比；仍只有同类任务的前后证据才能写变化，否则写“本周表现”。",
        None => "未提供覆盖说明：不能声称采集完整，不得输出认知升降结论。",
    };
    let coverage_raw = coverage
        .map(|note| note.summary)
        .unwrap_or("未提供覆盖说明。");

    let prescription_section = if with_prescription {
        r#"

## 上周假设复查
逐条对照“上周的认知假设与实验”：实验是否真的做了、假设在本期会话里是成立、被推翻还是证据不足。实验未执行不能推出你没有进步；干预后的成功也不能自动否定此前的习惯。若卡片附有“确定性计数”，先用它判断实验是否执行：它是 refine 直接在原始会话里统计检测信号的结果，比各维度摘要更可靠；用样例区分真实执行与只是讨论这句话，并写出计数。每个判断引用本期具体会话或决策作证据；没有证据就写“证据不足”，不得补猜。没有上周卡片时只写“首期，无可复查假设”。

## 本周认知假设
只写一个关于“你如何思考、判断或决策”的假设（不是代码或项目该改什么）。格式:
- **假设**: 一句话，可被证伪
- **证据**: 至少 2 条可归到你的本期观测（按归因规则，注明 [主体] 标签与原话）；不足 2 条时写“证据不足”，假设仅作待验证问题
- **反例条件**: 下周看到什么就说明假设不成立

## 本周实验
只写一个未来 7 天内可做的小行为实验，服务于检验上面的假设。格式:
- **做法**: 一句话、60 字以内，写清在什么情境下做什么（会每天显示在终端）
- **观察信号**: 下周复查时在会话里看什么来判断是否发生、是否有效
- **检测信号**: `一个短语`——实验真正执行时会逐字出现在聊天里的固定短语（如约定要写的行首），refine 下周据此直接统计原始会话"#
    } else {
        ""
    };
    // Demote the card's headings so they cannot be mistaken for the output structure.
    let previous_card_raw = previous_card
        .map(str::trim)
        .filter(|card| !card.is_empty())
        .map(|card| card.replace("## ", "### "))
        .unwrap_or_else(|| "无（首期）".to_string());

    let attribution_rules = ATTRIBUTION_RULES;
    let delta_raw = delta_summary
        .unwrap_or("未提供可比较的前一等长窗口。本报告是显式全历史 snapshot，不输出跨期变化。");
    let total_sessions = stats.total_sessions;
    let render = |delta: &str, coverage: &str, stats: &str, analysis: &str, card: &str| {
        format!(
            r#"以下是对一位开发者 {sessions} 个 AI 编程会话的多维度分析结果。
请综合所有分析，生成一份聚焦认知升级的周报。不要恭维，不要评定能力段位或给出专家占比。

## Delta-first contract
报告开头必须先写新增、消失、反转和证据缺口；只有完成变化解释后，才写稳定基线。
{delta}

## 数据覆盖
{coverage}
{coverage_guard}

## 全局数据
{stats}

## Cohort 与数据质量
{quality}
{trend_guard}

## 判断主体
{attribution_rules}

## 上周的认知假设与实验
{card}

## 各维度分析
{analysis}

---

请生成最终报告，严格按以下结构输出 markdown:

# Session Insights Report

## 本期变化
依次写新增、消失、反转和证据缺口。没有证据时明确写“不可判定”，不得补猜；没有显式时序证据、数据质量或覆盖不允许时，写“趋势不可判定”。采集不完整时照写“采集不完整”。

## 本周你作出的判断
最多 3 条，只用可归到你的观测：写原话要点、所在项目和后续结果。没有时写“本周无可归到你的判断证据”。会话数、认知水平标签、项目数或 bug/decision 数量不代表能力、工时、缺陷率或回报。
{prescription_section}

## 稳定基线
一段话概括仍然成立的整体状态，附关键数字并引用具体项目名。

## 阻力热点
最多 3 行表格: | 问题类型 | 频率 | 典型例子 | 归因 |
归因只能填：用户事前未说明 / 用户已说明但 Agent 违背 / Agent 执行问题 / 主体不明，依据判断主体规则。"#,
            sessions = total_sessions,
            delta = delta,
            coverage = coverage,
            coverage_guard = coverage_guard,
            stats = stats,
            quality = quality_summary,
            trend_guard = trend_guard,
            attribution_rules = attribution_rules,
            card = card,
            analysis = analysis,
        )
    };

    let skeleton = render("", "", "", "", "");
    let remaining = max_chars.saturating_sub(skeleton.chars().count());
    let delta_budget = remaining / 5;
    let coverage_budget = remaining / 10;
    let stats_budget = remaining / 8;
    let card_budget = remaining / 10;
    let analysis_budget =
        remaining.saturating_sub(delta_budget + coverage_budget + stats_budget + card_budget);
    let delta = truncate_component(delta_raw, delta_budget);
    let coverage = truncate_component(coverage_raw, coverage_budget);
    let stats = truncate_component(&stats_summary, stats_budget);
    let card = truncate_component(&previous_card_raw, card_budget);
    let analysis = truncate_component(combined_analysis, analysis_budget);
    let prompt = render(&delta, &coverage, &stats, &analysis, &card);
    truncate_component(&prompt, max_chars)
}

fn truncate_component(text: &str, max_chars: usize) -> String {
    let text_chars = text.chars().count();
    if text_chars <= max_chars {
        return text.to_string();
    }
    let marker_chars = SECTION_TRUNCATION_MARKER.chars().count();
    if max_chars <= marker_chars {
        return text.chars().take(max_chars).collect();
    }
    let mut truncated: String = text.chars().take(max_chars - marker_chars).collect();
    truncated.push_str(SECTION_TRUNCATION_MARKER);
    truncated
}

/// Latest hypothesis + experiment card, overwritten each week, reviewed by the
/// next report and shown by `mirror motd`.
pub const EXPERIMENT_CARD_URL: &str = "insights-v2://experiment/latest";

const CARD_START: &str = "## 本周认知假设";

/// The hypothesis + experiment sections of a weekly report, carried into the
/// next week's prompt for review. `None` when the report has no card.
pub fn extract_experiment_card(report: &str) -> Option<String> {
    let lines: Vec<&str> = report.lines().collect();
    let start = lines.iter().position(|line| line.trim() == CARD_START)?;
    let hypothesis = &lines[start + 1..];
    // A new peer heading ends each section, even when the model omits the
    // usual baseline heading. Never pull an unrelated action into next week.
    let is_heading = |line: &&str| {
        let line = line.trim_start();
        line.starts_with("## ") || line.starts_with("# ")
    };
    let experiment = hypothesis.iter().position(is_heading)?;
    if hypothesis[experiment].trim() != "## 本周实验"
        || !hypothesis[..experiment]
            .iter()
            .any(|line| !line.trim().is_empty())
    {
        return None;
    }
    let body = &hypothesis[experiment + 1..];
    let end = body.iter().position(is_heading).unwrap_or(body.len());
    if !body[..end].iter().any(|line| !line.trim().is_empty()) {
        return None;
    }
    Some(
        lines[start..start + experiment + 2 + end]
            .join("\n")
            .trim()
            .to_string(),
    )
}

/// The value of a `- **label**: value` bullet in an experiment card.
fn card_field<'a>(card: &'a str, label: &str) -> Option<&'a str> {
    let marker = format!("**{label}**");
    card.lines().find_map(|line| {
        let rest = line.split_once(marker.as_str())?.1;
        let value = rest.trim_start_matches([':', '：', ' ']).trim();
        (!value.is_empty()).then_some(value)
    })
}

/// The literal phrase the card asks refine to count in raw sessions.
pub fn experiment_card_signal(card: &str) -> Option<String> {
    let value = card_field(card, "检测信号")?;
    let start = value.find('`')? + 1;
    let len = value[start..].find('`')?;
    let phrase = value[start..start + len].trim();
    (!phrase.is_empty()).then(|| phrase.to_string())
}

/// What to do this week, for a one-line reminder.
pub fn experiment_card_action(card: &str) -> Option<String> {
    card_field(card, "做法").map(str::to_string)
}

pub const INSIGHTS_SYSTEM_PROMPT: &str = "你是认知教练。\
基于开发者的真实编程会话观测数据，找出可证伪的思维模式假设并设计小实验。\
所有判断必须引用具体数据作为证据。禁止泛泛而谈。\
Agent 的执行错误不得算作用户的认知习惯；判断主体不明时保留未知，不据此评价用户。\
使用中文。用第二人称'你'。";

pub const ROUTE_SYSTEM_PROMPT: &str = "你是技术成长分析师。\
基于开发者的编程会话数据分析特定维度。\
所有判断必须引用具体数据。Agent 的执行错误不得归因于开发者；主体不明时写未知。\
控制在 3000 字以内。使用中文。";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_route_results_orders_by_id() {
        let results = vec![
            RouteResult {
                route_id: 3,
                route_title: "C".into(),
                content: "c".into(),
            },
            RouteResult {
                route_id: 1,
                route_title: "A".into(),
                content: "a".into(),
            },
        ];
        let merged = merge_route_results(&results);
        assert!(merged.find("## A").unwrap() < merged.find("## C").unwrap());
    }

    #[test]
    fn degraded_final_prompt_forbids_trend_claims() {
        let stats = GlobalStats {
            total_sessions: 1,
            total_decisions: 1,
            total_bugfixes: 0,
            total_summaries: 1,
            cognitive_levels: Default::default(),
            collaboration_modes: Default::default(),
            tool_frequency: Default::default(),
            project_ranking: vec![("refine".into(), 1)],
        };
        let quality = DataQualityStats {
            input_observations: 3,
            linked_observations: 2,
            detached_observations: 1,
            mode_excluded_observations: 0,
            source_excluded_observations: 0,
            curation_excluded_observations: 0,
            eligible_observations: 2,
            ambiguous_project_alias_observations: 0,
            ambiguous_project_aliases: 0,
            cohort_identity: "sha256:test".into(),
        };

        let prompt = build_final_prompt("analysis", &stats, &quality, false);
        assert!(prompt.contains("DEGRADED"));
        assert!(prompt.contains("不得据此输出跨期趋势"));
        assert!(prompt.contains("趋势不可判定"));
    }

    #[test]
    fn fair_merge_counts_unicode_and_keeps_every_route() {
        let results: Vec<RouteResult> = (1..=4)
            .map(|id| RouteResult {
                route_id: id,
                route_title: format!("路由{id}"),
                content: format!("证据{id}{}", "中".repeat(100)),
            })
            .collect();
        let merged = merge_route_results_with_budget(&results, 160, 3);
        assert!(merged.chars().count() <= 160);
        for id in 1..=4 {
            assert!(merged.contains(&format!("## 路由{id}")));
            assert!(merged.contains(&format!("证据{id}")));
        }
        assert!(merged.find("## 路由4").unwrap() < merged.find("## 路由1").unwrap());
    }

    #[test]
    fn delta_prompt_leads_with_changes_before_baseline() {
        let stats = GlobalStats {
            total_sessions: 1,
            total_decisions: 0,
            total_bugfixes: 0,
            total_summaries: 1,
            cognitive_levels: Default::default(),
            collaboration_modes: Default::default(),
            tool_frequency: Default::default(),
            project_ranking: vec![("refine".into(), 1)],
        };
        let prompt = build_final_prompt_with_delta(
            "analysis",
            &stats,
            &DataQualityStats::default(),
            Some("新增: refine"),
            None,
            None,
            false,
        );
        assert!(prompt.find("## 本期变化").unwrap() < prompt.find("## 稳定基线").unwrap());
        assert!(prompt.contains("新增: refine"));
    }

    #[test]
    fn final_prompt_strictly_counts_long_cjk_and_all_sections() {
        let stats = GlobalStats {
            total_sessions: 1,
            total_decisions: 1,
            total_bugfixes: 1,
            total_summaries: 1,
            cognitive_levels: Default::default(),
            collaboration_modes: Default::default(),
            tool_frequency: Default::default(),
            project_ranking: vec![("超长项目".repeat(500), 1)],
        };
        let cap = 3_000;
        let prompt = build_final_prompt_with_delta_and_budget(
            &"分析证据".repeat(2_000),
            &stats,
            &DataQualityStats::default(),
            Some(&"变化证据".repeat(2_000)),
            None,
            Some(&"上周卡片".repeat(2_000)),
            true,
            cap,
        );
        assert!(prompt.chars().count() <= cap);
        assert!(prompt.contains("## Delta-first contract"));
        assert!(prompt.contains("## Cohort 与数据质量"));
        assert!(prompt.contains("# Session Insights Report"));
        assert!(prompt.contains(SECTION_TRUNCATION_MARKER));
    }

    fn one_session_stats() -> GlobalStats {
        GlobalStats {
            total_sessions: 1,
            total_decisions: 0,
            total_bugfixes: 0,
            total_summaries: 1,
            cognitive_levels: Default::default(),
            collaboration_modes: Default::default(),
            tool_frequency: Default::default(),
            project_ranking: vec![("refine".into(), 1)],
        }
    }

    #[test]
    fn weekly_prompt_reviews_last_card_before_proposing_one() {
        let prompt = build_final_prompt_with_delta(
            "analysis",
            &one_session_stats(),
            &DataQualityStats::default(),
            Some("新增: refine"),
            None,
            Some("## 本周认知假设\n- **假设**: 需求模糊时先委托再纠偏"),
            true,
        );
        assert!(prompt.contains("需求模糊时先委托再纠偏"));
        let review = prompt.find("## 上周假设复查").unwrap();
        let hypothesis = prompt.find("## 本周认知假设\n只写一个").unwrap();
        let experiment = prompt.find("## 本周实验").unwrap();
        assert!(review < hypothesis && hypothesis < experiment);
        assert!(!prompt.contains("季度 OKR"));
        assert!(!prompt.contains("Dreyfus"));
    }

    #[test]
    fn first_week_prompt_says_there_is_no_card() {
        let prompt = build_final_prompt_with_delta(
            "analysis",
            &one_session_stats(),
            &DataQualityStats::default(),
            None,
            None,
            None,
            true,
        );
        assert!(prompt.contains("## 上周的认知假设与实验\n无（首期）"));
    }

    #[test]
    fn experiment_card_spans_hypothesis_and_experiment_only() {
        let report = "# Session Insights Report\n\n## 上周假设复查\n首期\n\n## 本周认知假设\n- **假设**: A\n\n## 本周实验\n- **做法**: B\n\n## 稳定基线\n基线";
        let card = extract_experiment_card(report).unwrap();
        assert!(card.starts_with("## 本周认知假设"));
        assert!(card.contains("**做法**: B"));
        assert!(!card.contains("稳定基线"));
        assert!(!card.contains("上周假设复查"));
        assert!(extract_experiment_card("# 旧格式报告\n## 成长处方").is_none());
    }

    #[test]
    fn experiment_card_rejects_empty_or_disconnected_sections() {
        for report in [
            "## 本周认知假设\n  \n## 本周实验\n- **做法**: B",
            "## 本周认知假设\n- **假设**: A\n## 本周实验\n",
            "## 本周认知假设\nA\n## 本周实验\n  \n## 本期变化\n- **做法**: unrelated",
            "## 本周认知假设\nA\n## 本期变化\nB\n## 本周实验\nC",
        ] {
            assert!(extract_experiment_card(report).is_none(), "{report}");
        }
    }

    #[test]
    fn experiment_card_stops_before_other_sections_without_a_baseline() {
        let card = "## 本周认知假设\nA\n## 本周实验\n### 步骤\n- **做法**: B";
        for next in ["## 本期变化", "# 附录"] {
            let report = format!("{card}\n\n{next}\n- **检测信号**: `other`");
            let extracted = extract_experiment_card(&report).unwrap();
            assert_eq!(extracted, card);
            assert_eq!(experiment_card_action(&extracted).as_deref(), Some("B"));
            assert_eq!(experiment_card_signal(&extracted), None);
        }
    }

    #[test]
    fn card_fields_feed_counting_and_reminders() {
        let card = "## 本周认知假设\n- **假设**: A\n\n## 本周实验\n- **做法**: 完成前写一行\n- **观察信号**: 看返工\n- **检测信号**: `已验：`——行首";
        assert_eq!(experiment_card_signal(card).as_deref(), Some("已验："));
        assert_eq!(
            experiment_card_action(card).as_deref(),
            Some("完成前写一行")
        );
        assert_eq!(experiment_card_signal("- **检测信号**: 无反引号"), None);
        assert_eq!(experiment_card_action("## 本周实验\n"), None);
    }

    #[test]
    fn experiment_card_requires_ordered_complete_sections() {
        for report in [
            "## 本周认知假设\n假设",
            "## 本周实验\n做法\n## 本周认知假设\n假设",
            "## 本周认知假设\n假设\n## 稳定基线\n基线\n## 本周实验\n做法",
            "正文提到 ## 本周认知假设\n假设\n## 本周实验\n做法",
        ] {
            assert!(extract_experiment_card(report).is_none(), "{report}");
        }
    }

    #[test]
    fn weekly_prompt_asks_for_a_countable_signal_and_uses_counts() {
        let prompt = build_final_prompt_with_delta(
            "analysis",
            &one_session_stats(),
            &DataQualityStats::default(),
            None,
            None,
            None,
            true,
        );
        assert!(prompt.contains("**检测信号**"));
        assert!(prompt.contains("确定性计数"));
    }

    #[test]
    fn incomparable_coverage_forbids_rise_and_fall_conclusions() {
        // Issue #264: 47 sessions from two sources against 2 from one.
        let summary =
            "- 来源: 本期 claude 30 会话 / codex 17 会话；上期 codex 2 会话\n- 纵向可比: 不可比";
        let prompt = build_final_prompt_with_delta(
            "analysis",
            &one_session_stats(),
            &DataQualityStats::default(),
            Some("可比总量: sessions 2→47"),
            Some(CoverageNote {
                summary,
                trend_comparable: false,
            }),
            None,
            true,
        );
        assert!(prompt.contains(summary));
        assert!(prompt.contains("前后两期覆盖不可比：不得输出任何认知、能力或习惯的升降"));
        assert!(prompt.contains("只写“本周表现”"));
        assert!(prompt.find("## 数据覆盖").unwrap() < prompt.find("## 全局数据").unwrap());

        let comparable = build_final_prompt_with_delta(
            "analysis",
            &one_session_stats(),
            &DataQualityStats::default(),
            None,
            Some(CoverageNote {
                summary: "- 纵向可比: 可比",
                trend_comparable: true,
            }),
            None,
            true,
        );
        assert!(!comparable.contains("前后两期覆盖不可比"));
        assert!(comparable.contains("同类任务的前后证据"));
    }

    #[test]
    fn final_prompt_carries_attribution_rules_and_drops_habit_column() {
        let prompt = build_final_prompt_with_delta(
            "analysis",
            &one_session_stats(),
            &DataQualityStats::default(),
            None,
            None,
            None,
            true,
        );
        assert!(prompt.contains(ATTRIBUTION_RULES));
        assert!(prompt.contains("| 问题类型 | 频率 | 典型例子 | 归因 |"));
        assert!(
            prompt.contains("用户事前未说明 / 用户已说明但 Agent 违背 / Agent 执行问题 / 主体不明")
        );
        assert!(!prompt.contains("背后的判断习惯"));
        assert!(prompt.contains("## 本周你作出的判断"));
        // Prior-period friction is absent from the LLM input, so do not ask
        // it to invent a longitudinal comparison of corrections.
        assert!(!prompt.contains("## 重复纠正与返工"));
        // Without a coverage note nothing may claim complete collection.
        assert!(prompt.contains("未提供覆盖说明：不能声称采集完整"));
        // The judgement section sits before the card, so the card stays intact.
        assert!(
            prompt.find("## 本周你作出的判断").unwrap() < prompt.find("## 上周假设复查").unwrap()
        );
        assert!(INSIGHTS_SYSTEM_PROMPT.contains("Agent 的执行错误不得算作用户的认知习惯"));
    }
}
