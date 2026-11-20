//! 报告合并与最终 prompt 生成
//!
//! 将 10 路 LLM 分析结果合并为最终报告

use super::attribution::{ATTRIBUTION_RULES, RESULT_BOUNDARIES};
use super::clustering::{DataQualityStats, GlobalStats};
use serde::{Deserialize, Serialize};

const MAX_FINAL_CONTEXT: usize = 36_000;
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
    levels.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    let level_strs: Vec<String> = levels
        .iter()
        .map(|(k, v)| format!("{}({})", k, v))
        .collect();
    out.push_str(&level_strs.join(", "));

    out.push_str("\n协作模式分布: ");
    let mut modes: Vec<_> = stats.collaboration_modes.iter().collect();
    modes.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportGuidance {
    Omit,
    Actions,
    ProposeExperiment,
}

const GROWTH_HEADING: &str = "## L4 成长处方";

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
        if with_prescription {
            ReportGuidance::ProposeExperiment
        } else {
            ReportGuidance::Omit
        },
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
    guidance: ReportGuidance,
) -> String {
    build_final_prompt_with_delta_and_budget(
        combined_analysis,
        stats,
        quality,
        delta_summary,
        coverage,
        guidance,
        MAX_FINAL_CONTEXT,
    )
}

/// Every prompt section shares one strict Unicode-character budget. Static
/// headings, separators, quality text, templates, and truncation markers are
/// accounted before allocating the remaining budget to dynamic evidence.
pub fn build_final_prompt_with_delta_and_budget(
    combined_analysis: &str,
    stats: &GlobalStats,
    quality: &DataQualityStats,
    delta_summary: Option<&str>,
    coverage: Option<CoverageNote<'_>>,
    guidance: ReportGuidance,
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

    let prescription_section = growth_outline(guidance);
    let attribution_rules = ATTRIBUTION_RULES;
    let delta_raw = delta_summary
        .unwrap_or("未提供可比较的前一等长窗口。本报告是显式全历史 snapshot，不输出跨期变化。");
    let total_sessions = stats.total_sessions;
    let render = |delta: &str, coverage: &str, stats: &str, analysis: &str| {
        format!(
            r#"以下是对一位开发者 {sessions} 个 AI 编程会话的多维度分析结果。
请综合所有分析，生成一份聚焦认知升级的长篇周报。先找出能贯穿项目、判断、阻力和处方的核心案例。将叙事篇幅放在 L1 的案例细节。证据充分时，L1 约 3,000 至 3,600 个可见字符，统计和清单另计。证据稀薄时缩短或留待核对。避免泛泛夸奖、能力段位和专家占比。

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
{RESULT_BOUNDARIES}

## 各维度分析
{analysis}

涉及进展、数量或交付时先找「会话进展摘录」里的具体状态，补全同一案例中已完成、待处理及无法核实的各项。路由分析用于发现案例；它的概括不覆盖会话摘录的明确状态。
写重点项目时先核对近期会话的收尾。提案之后出现业务约束、撤回或新的实测结果时，保留原提案、后来的变化和实际结局。带版本或设备的验收和发行分别写，保留通过、失败、跳过的分项。标题总数与分项不一致时，不沿用标题总数。摘要明确记录的用户澄清可以作为会话里的转述并带来源，不把混合消息推断为个人习惯，也不伪造原话。
主线按实际先后写。较早一轮的版本、验收对象与结果如果和后续不同，保留这个独立里程碑。例如一次升级验证与另一次真机走查应各有自己的结果。材料不足时保留待查版本或未验项。

---

请生成最终报告，只输出以下 Markdown 章节:

# Session Insights Report

## 本期变化
依次写新增、消失、反转和证据缺口，解释实际发生的变化。项目标签变动使用确定性摘要，避免推算新的项目总量。没有时序证据或覆盖不可比时写“趋势不可判定”。采集不完整时照写“采集不完整”。

## L1 项目事实
以小标题分出两至三条有充分事实的重点主线。主线各写三至五个有内容的短段，并以实际进展为顺序。先写当时的问题和可选方案，再写是谁作了选择、哪项证据或反馈让做法改变、改动如何落地，以及最后核验到了哪一步。重要案例给出足以找到记录的文件、版本、PR、实际观察或动作顺序。其余有实质进展的项目按相关主题归并，保留决定及证据缺口，没有原话用转述。把临时目录、批量实验标识和真实项目区分开，项目标签数只使用确定性清单提供的统计。

## L2 技术决策与模式
把跨项目反复出现的决策连起来。每个模式列出至少两个独立案例和结果，解释解决了什么、取舍的代价、适用边界；单例保留为项目观察。只把明示或明确接受的判断归给用户。若证据足够，补一个技术雷达，写清工具或方案是在稳定使用、试用、评估还是暂缓，并附真实使用或决策证据。

### 认知演进
- **双环学习**：写清哪个案例沿用原规则修正做法，哪个案例因新证据改了假设、目标或判据。给出同一任务内的旧规则、触发证据、新规则和采纳主体。不同决策不可拼成一条因果链。只看到 Agent 初步排查或建议时标作 Agent 观察；用户是否采纳、执行是否奏效分别核对。
- **学习深度（Bloom）与技能成长（Dreyfus）**：用实例写清在具体领域做到哪一步，如应用方法、解释机制、权衡证据或设计规则。仅在有同类前后表现时描述技能变化；禁止按模型标签评段位。
- **判断校准与知识迁移**：写清调整证据口径或收回结论的动作。只有对话明示从一处沿用到另一处，且有执行记录，才写实际迁移。两处有相似做法或同一短语，只写平行案例。没有直接证据就写尚未核实迁移。
- **成长趋势**：仅当覆盖可比且有同类任务的前后证据时讨论变化，其余只写本期能观察到什么。

### 跨期追踪
只在「认知演进」路由有两侧具体会话证据时写前后对照，最多两条。项目变动标签和会话数不作案例证据。每条写前期的实际做法、本期是否由同一主体沿用或调整了判据（明确写任务和日期）、两次各自可核对的结果以及下次所需证据。提出方案、开始重跑、测试通过与最终交付是不同状态；仅看到其中一步就停在该步。有来源标记时保留可查的会话文档引用；无时序或结果则留缺口。相同任务名或同类措辞不等于采用，也不能据此说返工减少。仅一组对照时只讨论该案例；整体变化需覆盖可比且有重复的同类证据。覆盖不足时允许如实列举各期案例，方向和长期效果保留待验证。没有可核实的同类对照时写清缺哪一侧，用本期案例提出下一次要核对的动作和结果。既有实验到期复查仍在 L4。全历史报告无前一等长窗口时略去本节。

## L3 阻力与根因
按重复的机制整理阻力。追踪触发条件、实际哪里偏离、该由谁承担、出现了什么返工或损失，以及怎样提前发现。把真实案例和根因推断分开；频率仅使用输入支持且单位明确的数字。再分析 AI 协作在哪一步帮忙、在哪一步出错、用户何时介入以及结果。会话数、认知水平标签、项目数和 bug/decision 数量只描述观测，不作为能力、工时或缺陷率指标。{prescription_section}"#,
            sessions = total_sessions,
            delta = delta,
            coverage = coverage,
            coverage_guard = coverage_guard,
            stats = stats,
            quality = quality_summary,
            trend_guard = trend_guard,
            attribution_rules = attribution_rules,
            analysis = analysis,
        )
    };

    let skeleton = render("", "", "", "");
    let remaining = max_chars.saturating_sub(skeleton.chars().count());
    let delta_budget = remaining / 5;
    let coverage_budget = remaining / 10;
    let stats_budget = remaining / 8;
    let delta = truncate_component(delta_raw, delta_budget);
    let coverage = truncate_component(coverage_raw, coverage_budget);
    let stats = truncate_component(&stats_summary, stats_budget);
    let metadata_chars = delta.chars().count() + coverage.chars().count() + stats.chars().count();
    let analysis = truncate_component(combined_analysis, remaining.saturating_sub(metadata_chars));
    let prompt = render(&delta, &coverage, &stats, &analysis);
    truncate_component(&prompt, max_chars)
}

fn growth_outline(guidance: ReportGuidance) -> String {
    let experiment_section = if guidance == ReportGuidance::ProposeExperiment {
        r#"

### 本周认知假设
只写一个可在下一周的同类真实任务中用行为和结果检验的假设。格式:
- **假设**: 一句话，可被证伪
- **证据**: 至少 2 条可归到你的本期观测，写清各自的判断、结果和 [主体] 标签。仅在证据提供逐字原话时直接引用。会话数、协作模式比例和 Agent 失误不能佐证你的判断习惯。证据不足时，只提出待验证问题
- **反例条件**: 下周看到什么就说明假设不成立

### 本周实验
只写一个未来 7 天内可做的小行为实验。实验的做法和结果应能直接检验上面这条假设。格式:
- **做法**: 一句话、60 字以内，写清在什么情境下做什么（会每天显示在终端）
- **观察信号**: 记录用户做了什么、首版交付是否达到约定、后来有没有重复纠正。缺少可判定的任务结果时保留未知
- **检测信号**: `一个短语`——实验中约定使用的固定短语，用于定位可能相关的原始会话"#
    } else {
        ""
    };
    if guidance == ReportGuidance::Omit {
        String::new()
    } else {
        format!(
            r#"

{GROWTH_HEADING}
### 你做得好的地方
挑一至两项值得保留的做法。每项回指本期一个有证据的选择，展开当时的取舍、核验动作和实际结果。说明换到另一类情境时还能否沿用。
### 阻力热点
从 L3 挑一至两处最值得提前介入的阻力。写清本次观察到的偏离、下次最早能在哪一步看见信号，以及谁负责处理。只有原话明确交代事前的要求和安排时才评论这一环节。
### 技能路线图
沿本周案例写一至三条进阶路线。分别说明已经做到哪一步、目前卡在哪、选哪件手上的任务练习、到什么表现才算掌握。每条展开一次能执行的练习，写清用哪份输入或版本、做哪几个动作、怎样识别一个典型失败、完成后留下哪一条凭证。优先沿用手头任务实际存在的验收表或产物。
### AI 协作改进
用本周案例选择下一次要练的任务。直接从“下一次开始”写起。用三项写下次开始时何时请用户拍板、执行时 Agent 可以独立核验什么、交付时需要带回什么，再给一句能原样使用的委托指令。本节只写未来的分工与动作。
### 下一步行动
按影响、成本和已有证据排序，给最多 3 项现在可做的行动。每项写清对应哪个案例或根因、在什么任务中改变什么、用什么结果判断有效。至少一项落在取舍或协作方式；项目修复要说明如何验证复发减少。证据只支持继续观察时，明确所需证据。{experiment_section}"#,
        )
    }
}

/// Request the detailed prescription after the week's case facts are available.
pub fn build_growth_prompt(report: &str, analysis: &str, guidance: ReportGuidance) -> String {
    let outline = growth_outline(guidance);
    let body = truncate_component(report, 12_000);
    let evidence = truncate_component(analysis, 18_000);
    format!(
        r#"为这份认知周报续写成长处方。正文从 {GROWTH_HEADING} 开始，按下列五个小节写，之后按要求保留实验部分。
选择已在前面展开的关键案例。写到读者拿同一项任务就能练，知道什么时候该停、谁来核对、练完留什么证据。
有充分案例时，成长处方约 2,800 至 3,400 个可见字符。用二至三条具体技能路线贯穿全文，每条用短段写明本周做到了什么、同一办法在哪些条件下失效、下一次的练习任务、起点和完成判据。用“案例—判断—练习”的对应关系保持细节。
把处方写成可试的行动。结论、实际执行和未验证效果分别表述。不能从结果偏离推断用户事前没说明，也不能把 Agent 提议或自述续写为用户确认。技能阶段和跨期效果以可核对的事实为准。
{ATTRIBUTION_RULES}
{RESULT_BOUNDARIES}
前文只用于定位案例，不能当作独立证据。处方若需要复述进展，逐项对照分析证据，缺少佐证的结果留待核对。练习写成未来动作。
介绍练习起点时写已经观察到的行为。仅凭交付范围变化，应直接描述起初交付和后续核对的差别；事前提过哪些要求按未知处理。练习沿用已有核验对象、字段和版本；缺少文档时用可见结果描述完成判据。

## 周报已写出的案例与判断
{body}

## 分析证据
{evidence}

## 输出
只写成长处方，不重写前文。如未要求新实验，就不新增认知假设和实验，也不改写上期实验。
{outline}"#,
    )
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

/// Active experiment card, shown by `mirror motd` and carried through its seven-day window.
pub const EXPERIMENT_CARD_URL: &str = "insights-v2://experiment/latest";

const CARD_START: &str = "### 本周认知假设";
const EXPERIMENT_START: &str = "### 本周实验";

/// Place the program's observation evidence in L4, separate from model prose.
pub fn attach_experiment_review(report: &str, review: &str) -> String {
    let marker = format!("\n{GROWTH_HEADING}\n");
    match report.split_once(&marker) {
        Some((before, after)) => format!("{before}{marker}\n{review}\n\n{}", after.trim_start()),
        None => format!("{report}\n\n{GROWTH_HEADING}\n\n{review}"),
    }
}

/// The hypothesis + experiment sections of a weekly report.
pub fn extract_experiment_card(report: &str) -> Option<String> {
    let lines: Vec<&str> = report.lines().collect();
    let start = lines.iter().position(|line| line.trim() == CARD_START)?;
    let next = &lines[start + 1..];
    let is_section = |line: &&str| {
        let line = line.trim_start();
        line.starts_with("## ") || line.starts_with("### ")
    };
    let experiment = next.iter().position(is_section)?;
    if next[experiment].trim() != EXPERIMENT_START {
        return None;
    }
    let end = next[experiment + 1..]
        .iter()
        .position(is_section)
        .map_or(lines.len(), |index| start + 2 + experiment + index);
    Some(lines[start..end].join("\n").trim().to_string())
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
基于真实编程会话的观测数据分析证据。只在输出提纲要求时提出可证伪假设和实验。\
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
    fn delta_prompt_leads_with_changes_before_project_facts() {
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
            ReportGuidance::Omit,
        );
        assert!(prompt.find("## 本期变化").unwrap() < prompt.find("## L1 项目事实").unwrap());
        assert!(prompt.contains("新增: refine"));
        assert!(!prompt.contains(GROWTH_HEADING));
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
            ReportGuidance::ProposeExperiment,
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
    fn weekly_prompt_aligns_experiment_with_the_hypothesis() {
        let prompt = build_final_prompt_with_delta(
            "analysis",
            &one_session_stats(),
            &DataQualityStats::default(),
            Some("新增: refine"),
            None,
            ReportGuidance::ProposeExperiment,
        );
        let hypothesis = prompt.find(CARD_START).unwrap();
        let experiment = prompt.find(EXPERIMENT_START).unwrap();
        assert!(prompt.find(GROWTH_HEADING).unwrap() < hypothesis && hypothesis < experiment);
        assert!(prompt.contains("实验的做法和结果应能直接检验上面这条假设"));
        assert!(prompt.contains("首版交付是否达到约定"));
        assert!(prompt.contains("**检测信号**"));
        assert!(!prompt.contains("## 上期实验复查"));
        assert!(!prompt.contains("季度 OKR"));
        assert!(prompt.contains("禁止按模型标签评段位"));
    }

    #[test]
    fn report_with_no_new_card_does_not_request_an_experiment() {
        let prompt = build_final_prompt_with_delta(
            "analysis",
            &one_session_stats(),
            &DataQualityStats::default(),
            None,
            None,
            ReportGuidance::Actions,
        );
        assert!(prompt.contains(GROWTH_HEADING));
        assert!(prompt.contains("### 下一步行动"));
        assert!(!prompt.contains(CARD_START));
        assert!(!prompt.contains(EXPERIMENT_START));
    }

    #[test]
    fn growth_prompt_uses_main_report_and_preserves_experiment_scope() {
        let growth = build_growth_prompt("实际终端测试", "来源证据", ReportGuidance::Actions);
        assert!(growth.contains("实际终端测试") && growth.contains("来源证据"));
        assert!(growth.contains(GROWTH_HEADING) && growth.contains("### 技能路线图"));
        assert!(!growth.contains(CARD_START) && !growth.contains(EXPERIMENT_START));
        let due = build_growth_prompt(
            "实际终端测试",
            "来源证据",
            ReportGuidance::ProposeExperiment,
        );
        assert!(due.contains(CARD_START) && due.contains(EXPERIMENT_START));
    }

    #[test]
    fn experiment_review_is_inserted_under_growth_and_before_new_actions() {
        let report = "## L3 阻力与根因\n\n根因\n\n## L4 成长处方\n\n### 下一步行动\n行动";
        let review = "### 上期实验复查\n\n观察中，原实验继续保留。";
        let combined = attach_experiment_review(report, review);
        assert!(combined.contains(&format!("{GROWTH_HEADING}\n\n{review}\n\n### 下一步行动")));
        assert_eq!(combined.matches(GROWTH_HEADING).count(), 1);
    }

    #[test]
    fn experiment_card_spans_hypothesis_and_experiment_only() {
        let report = "# Session Insights Report\n\n## L4 成长处方\n\n### 上期实验复查\n首期\n\n### 本周认知假设\n- **假设**: A\n\n### 本周实验\n- **做法**: B\n\n### 附录\n补充";
        let card = extract_experiment_card(report).unwrap();
        assert!(card.starts_with(CARD_START));
        assert!(card.contains("**做法**: B"));
        assert!(!card.contains("附录"));
        assert!(!card.contains("上期实验复查"));
        assert!(extract_experiment_card("# 旧格式报告\n## 成长处方").is_none());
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
            "### 本周认知假设\n假设",
            "### 本周实验\n做法\n### 本周认知假设\n假设",
            "### 本周认知假设\n假设\n## 附录\n补充\n### 本周实验\n做法",
            "正文提到 ### 本周认知假设\n假设\n### 本周实验\n做法",
        ] {
            assert!(extract_experiment_card(report).is_none(), "{report}");
        }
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
            ReportGuidance::Actions,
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
            ReportGuidance::Actions,
        );
        assert!(!comparable.contains("前后两期覆盖不可比"));
        assert!(comparable.contains("同类任务的前后证据"));
    }

    #[test]
    fn full_report_preserves_attribution_and_rebuilds_analysis_layers() {
        let prompt = build_final_prompt_with_delta(
            "analysis",
            &one_session_stats(),
            &DataQualityStats::default(),
            None,
            None,
            ReportGuidance::ProposeExperiment,
        );
        assert!(prompt.contains(ATTRIBUTION_RULES));
        assert!(!prompt.contains("背后的判断习惯"));
        let layers = [
            "## L1 项目事实",
            "## L2 技术决策与模式",
            "### 认知演进",
            "### 跨期追踪",
            "## L3 阻力与根因",
            GROWTH_HEADING,
        ];
        for neighbors in layers.windows(2) {
            assert!(prompt.find(neighbors[0]).unwrap() < prompt.find(neighbors[1]).unwrap());
        }
        assert!(prompt.contains("至少两个独立案例"));
        for heading in [
            "双环学习",
            "学习深度",
            "判断校准与知识迁移",
            "成长趋势",
            "技能路线图",
            "AI 协作改进",
        ] {
            assert!(prompt.contains(heading));
        }
        assert!(prompt.contains("旧规则、触发证据、新规则和采纳主体"));
        assert!(prompt.contains("两处有相似做法或同一短语，只写平行案例"));
        assert!(prompt.contains("没有可核实的同类对照时写清缺哪一侧"));
        assert!(prompt.contains("L1 约 3,000 至 3,600 个可见字符"));
        assert!(prompt.contains("哪项证据或反馈让做法改变"));
        assert!(prompt.contains("选哪件手上的任务练习"));
        // Prior-period friction is absent from the LLM input, so do not ask
        // it to invent a longitudinal comparison of corrections.
        assert!(!prompt.contains("## 重复纠正与返工"));
        // Without a coverage note nothing may claim complete collection.
        assert!(prompt.contains("未提供覆盖说明：不能声称采集完整"));
        assert!(INSIGHTS_SYSTEM_PROMPT.contains("Agent 的执行错误不得算作用户的认知习惯"));
    }
}
