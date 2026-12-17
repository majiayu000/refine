//! 10 路 LLM 分析任务定义
//!
//! 每路专注一个维度，构建 ≤25K 的压缩上下文

use super::attribution::{SessionAttribution, ATTRIBUTION_RULES, RESULT_BOUNDARIES};
use super::clustering::{eligible_observations, ClusterResult, ProjectCluster};
use super::source_cohort::SessionCohortCluster;
use chrono::{DateTime, Utc};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

const MAX_ROUTE_CONTEXT: usize = 25_000;

/// 分析路由
#[derive(Debug, Clone)]
pub struct AnalysisRoute {
    pub id: usize,
    pub title: String,
    pub prompt: String,
}

/// Bounds for samples on both sides of the weekly comparison.
pub struct CognitiveComparison<'a> {
    pub previous: &'a SessionCohortCluster,
    pub previous_window: Range<DateTime<Utc>>,
    pub current_window: Range<DateTime<Utc>>,
}

impl<'a> CognitiveComparison<'a> {
    pub fn from_bounds(
        previous: Option<&'a SessionCohortCluster>,
        previous_start: Option<DateTime<Utc>>,
        current_start: Option<DateTime<Utc>>,
        cutoff: DateTime<Utc>,
    ) -> Option<Self> {
        let boundary = current_start?;
        Some(Self {
            previous: previous?,
            previous_window: previous_start?..boundary,
            current_window: boundary..cutoff,
        })
    }
}

/// 根据聚类结果规划 10 路分析任务
pub fn plan_routes(
    current: &SessionCohortCluster,
    comparison: Option<CognitiveComparison<'_>>,
    attributions: &HashMap<String, SessionAttribution>,
) -> Vec<AnalysisRoute> {
    let cluster = &current.cluster;
    let mut routes = Vec::new();
    let stats = &cluster.global_stats;

    routes.push(build_project_overview(1, cluster));
    routes.push(build_decision_patterns(2, cluster));
    routes.push(build_bug_patterns(3, cluster));
    routes.push(build_cognitive_evolution(
        4,
        current,
        comparison,
        attributions,
    ));
    routes.push(build_tech_radar(5, cluster));
    routes.push(build_ai_collaboration(6, cluster));
    routes.push(build_workflow_patterns(7, cluster));

    // Route 8-10: 大项目专项分析
    let big_projects: Vec<&ProjectCluster> = stats
        .project_ranking
        .iter()
        .filter_map(|(name, count)| {
            if *count >= 15 {
                cluster.projects.get(name)
            } else {
                None
            }
        })
        .take(3)
        .collect();

    for (i, project) in big_projects.iter().enumerate() {
        routes.push(build_project_deep_dive(8 + i, project));
    }

    // 补足到 10 路
    if routes.len() < 10 {
        routes.push(build_knowledge_network(routes.len() + 1, cluster));
    }
    if routes.len() < 10 {
        routes.push(build_friction_deep_dive(routes.len() + 1, cluster));
    }

    let quality = &cluster.data_quality;
    let trend_guard = if quality.is_degraded() {
        "数据质量为 DEGRADED；脱链、非 Session 来源或待核对人工修订已排除。禁止输出跨期趋势、增减或改善/退化判断。"
    } else {
        "这是单一 cohort 聚合；没有显式时序证据时，不得推断趋势。"
    };
    let cohort_header = format!(
        "## Cohort contract\neligible linked observations: {} | detached excluded: {} | mode excluded: {} | source excluded: {} | pending curation excluded: {} | linked ratio: {:.1}%\n{}\n\n{}\n{}\n\n",
        quality.eligible_observations,
        quality.detached_observations,
        quality.mode_excluded_observations,
        quality.source_excluded_observations,
        quality.curation_excluded_observations,
        quality.linked_ratio() * 100.0,
        trend_guard,
        ATTRIBUTION_RULES,
        RESULT_BOUNDARIES,
    );
    for route in &mut routes {
        route.prompt.insert_str(0, &cohort_header);
    }

    routes
}

fn build_project_overview(id: usize, cluster: &ClusterResult) -> AnalysisRoute {
    let stats = &cluster.global_stats;
    let mut ctx = format!(
        "总会话: {}, 总决策: {}, 总Bug修复: {}, 项目数: {}\n\n",
        stats.total_sessions,
        stats.total_decisions,
        stats.total_bugfixes,
        stats.project_ranking.len()
    );

    for (name, count) in stats.project_ranking.iter().take(15) {
        if let Some(p) = cluster.projects.get(name) {
            ctx.push_str(&format!(
                "## {} ({} sessions, {} decisions, {} bugs)\n",
                name,
                count,
                p.decision_titles.len(),
                p.bugfix_titles.len()
            ));
            for excerpt in p.summary_excerpts.iter().take(3) {
                ctx.push_str(&format!("{}\n", excerpt));
            }
            ctx.push('\n');
        }
        if ctx.chars().count() > MAX_ROUTE_CONTEXT {
            break;
        }
    }

    AnalysisRoute {
        id,
        title: "项目全景".to_string(),
        prompt: format!(
            r#"## 分析任务: 项目全景

按项目/领域分组，描述每个项目具体做了什么。
对每个重要项目（session >= 5），写 3-5 句叙事描述:
- 项目是什么、解决什么问题
- 做了哪些关键工作
- 代表性的技术决策或成就
小项目合并为综述。关键案例在同一句保留对象和进展状态；主体无法归到用户时写项目或 Agent。

## 数据
{}"#,
            truncate(&ctx, MAX_ROUTE_CONTEXT)
        ),
    }
}

fn build_decision_patterns(id: usize, cluster: &ClusterResult) -> AnalysisRoute {
    let mut ctx = String::new();
    for (name, _) in cluster.global_stats.project_ranking.iter().take(12) {
        if let Some(p) = cluster.projects.get(name) {
            if p.decision_titles.is_empty() {
                continue;
            }
            ctx.push_str(&format!(
                "## {} ({} decisions)\n",
                name,
                p.decision_titles.len()
            ));
            for d in p.decision_titles.iter().take(25) {
                ctx.push_str(&format!("- {}\n", d));
            }
            ctx.push('\n');
        }
        if ctx.chars().count() > MAX_ROUTE_CONTEXT {
            break;
        }
    }

    AnalysisRoute {
        id,
        title: "技术决策模式".to_string(),
        prompt: format!(
            r#"## 分析任务: 技术决策模式

从决策列表中:
1. 归纳 3-5 个反复出现的技术选型模式（如"偏好类型安全"、"选择嵌入式DB"）
2. 识别架构偏好（如"单体优先"、"trait抽象"）
3. 找出值得注意的不寻常决策
4. 每个模式引用 3-5 个具体决策作为证据

## 数据
{}"#,
            truncate(&ctx, MAX_ROUTE_CONTEXT)
        ),
    }
}

fn build_bug_patterns(id: usize, cluster: &ClusterResult) -> AnalysisRoute {
    let mut ctx = String::new();
    for (name, _) in cluster.global_stats.project_ranking.iter().take(12) {
        if let Some(p) = cluster.projects.get(name) {
            if p.bugfix_titles.is_empty() && p.frictions.is_empty() {
                continue;
            }
            ctx.push_str(&format!(
                "## {} ({} bugs, {} frictions)\n",
                name,
                p.bugfix_titles.len(),
                p.frictions.len()
            ));
            for b in p.bugfix_titles.iter().take(20) {
                ctx.push_str(&format!("- [bug] {}\n", b));
            }
            for f in p.frictions.iter().take(10) {
                ctx.push_str(&format!("- [friction] {}\n", f));
            }
            ctx.push('\n');
        }
        if ctx.chars().count() > MAX_ROUTE_CONTEXT {
            break;
        }
    }

    AnalysisRoute {
        id,
        title: "Bug 与阻力模式".to_string(),
        prompt: format!(
            r#"## 分析任务: Bug 与阻力模式

从 bug 和阻力列表中:
1. 归纳 top 5 最常见 bug 类型（如"类型不匹配"、"并发问题"）
2. 识别反复出现的阻力模式
3. 给出根因分析
4. 每种模式引用 3+ 具体例子
5. 建议可复制到 CLAUDE.md 的预防规则

## 数据
{}"#,
            truncate(&ctx, MAX_ROUTE_CONTEXT)
        ),
    }
}

fn build_cognitive_evolution(
    id: usize,
    current: &SessionCohortCluster,
    comparison: Option<CognitiveComparison<'_>>,
    attributions: &HashMap<String, SessionAttribution>,
) -> AnalysisRoute {
    let cluster = &current.cluster;
    let stats = &cluster.global_stats;
    let mut ctx = String::new();
    if let Some(comparison) = comparison {
        let previous = comparison.previous;
        ctx.push_str("## 跨期候选（按项目并列，尚未配对）\n");
        let previous_items = eligible_observations(&previous.cohort_items);
        let current_items = eligible_observations(&current.cohort_items);
        for (name, _) in stats
            .project_ranking
            .iter()
            .filter(|(name, _)| name != "other" && previous.cluster.projects.contains_key(name))
            .take(6)
        {
            ctx.push_str(&format!("### {name}\n"));
            for (period, cohort, items, window) in [
                (
                    "前一等长窗口",
                    previous,
                    &previous_items,
                    &comparison.previous_window,
                ),
                ("本期", current, &current_items, &comparison.current_window),
            ] {
                let progress = items
                    .iter()
                    .rev()
                    .filter_map(|item| {
                        if cohort.cluster.item_projects.get(item.id().as_str()) != Some(name) {
                            return None;
                        }
                        let doc = item.document_id()?;
                        let attribution = attributions.get(doc.as_str())?;
                        Some((item, doc, attribution))
                    })
                    .flat_map(|(item, doc, attribution)| {
                        attribution
                            .progress_within(item, window)
                            .into_iter()
                            .map(move |entry| (doc, entry))
                    });
                for (doc, entry) in progress.take(3) {
                    ctx.push_str(&format!(
                        "- {period} 进展 [会话文档: {}] {entry}\n",
                        doc.as_str()
                    ));
                }
                for (kind, label, sample_size) in
                    [("decision", "决策", 2), ("bugfix", "修复记录", 2)]
                {
                    let mut documents = HashSet::new();
                    for item in items
                        .iter()
                        .rev()
                        .filter(|item| {
                            cohort.cluster.item_projects.get(item.id().as_str()) == Some(name)
                                && item.tags().iter().any(|tag| tag.as_str() == kind)
                                && item.document_id().is_some_and(|doc| {
                                    attributions.get(doc.as_str()).is_some_and(|attribution| {
                                        attribution.entry_within(item.id().as_str(), window)
                                    }) && documents.insert(doc.as_str())
                                })
                        })
                        .take(sample_size)
                    {
                        if let Some(doc_id) = item.document_id() {
                            let excerpt: String = item.title().chars().take(220).collect();
                            ctx.push_str(&format!(
                                "- {period} {label} [会话文档: {}] {excerpt}\n",
                                doc_id.as_str()
                            ));
                        }
                    }
                }
            }
        }
        ctx.push('\n');
    }
    ctx.push_str("## 本期认知证据\n");
    for (name, _) in stats.project_ranking.iter().take(10) {
        if let Some(project) = cluster.projects.get(name) {
            ctx.push_str(&format!("## {name}\n"));
            for decision in project.decision_titles.iter().take(12) {
                ctx.push_str(&format!("- 决策：{decision}\n"));
            }
            for knowledge in project.knowledge_gained.iter().take(5) {
                ctx.push_str(&format!("- 形成的知识：{knowledge}\n"));
            }
            ctx.push('\n');
        }
        if ctx.chars().count() > MAX_ROUTE_CONTEXT {
            break;
        }
    }

    AnalysisRoute {
        id,
        title: "认知演进".to_string(),
        prompt: format!(
            r#"## 分析任务: 认知演进

基于有主体标记的决策和知识样本，保留具体项目、时序和证据来源。
开头先写「跨期追踪」，用于最终报告。最多选择两个可追踪的判断。先判断两期是不是同类任务，并核对验收对象、指标与行动结果。相同项目下统计安装数和统计消费额是不同对象，不能互相比。用两次不同会话的具体日期、项目和会话文档标记作为定位。选到的有效案例写清前期怎么判断、本期谁在什么环节用了什么判据、实际结果、下一次还需什么证据。明确区分用户判断、Agent 实际执行和结果。报告当前只看到了提议或标签时保留待验证。相同项目、相似词句、同一会话反复改动、只出现一次规则或只有一侧结果均不足以证明跨期改善。候选不足就写未找到可核实的同类对照；无前一等长窗口则说明无对照。下面再写本期分析。
若同类任务可追到两期，但本期只做到部分验收，可以比较项目流程走到哪一步；只在两侧实际结果可比时判断变化方向。保留引用、版本和本期未完成项。候选只是抽样，别写成查遍了全部会话。
1. 双环学习：区分沿用原规则修正做法、质疑原规则以及确实改了假设、目标或判据。找出旧规则、触发证据、新规则和谁采纳。没有执行或效果证据就保留未知。Agent 的发现或建议可以写成项目观察。
2. 学习深度（Bloom）：用实例说明是应用已知办法、分析机制、评估证据，还是设计了新的办法。只描述具体任务，不从会话等级标注推断个人能力或 Dreyfus 阶段。
3. 判断校准与知识迁移：找出收回结论、缩窄适用范围，或把同一判断用于另一情境的证据。两个相似案例本身不证明存在迁移。
4. 成长趋势：只有同领域、同类任务的前后时序证据才能讨论变化。缺少此类证据时只描述本期样本。

## 数据
{}"#,
            truncate(&ctx, MAX_ROUTE_CONTEXT)
        ),
    }
}

fn build_tech_radar(id: usize, cluster: &ClusterResult) -> AnalysisRoute {
    let mut ctx = String::new();
    let mut tools: Vec<_> = cluster.global_stats.tool_frequency.iter().collect();
    tools.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    ctx.push_str("工具使用频率:\n");
    for (tool, count) in tools.iter().take(50) {
        ctx.push_str(&format!("  {}: {}\n", tool, count));
    }

    ctx.push_str("\n架构讨论:\n");
    for (name, _) in cluster.global_stats.project_ranking.iter().take(10) {
        if let Some(p) = cluster.projects.get(name) {
            for a in p.architectures.iter().take(5) {
                ctx.push_str(&format!("- [{}] {}\n", name, a));
            }
        }
        if ctx.chars().count() > MAX_ROUTE_CONTEXT {
            break;
        }
    }

    AnalysisRoute {
        id,
        title: "技术雷达".to_string(),
        prompt: format!(
            r#"## 分析任务: 个人技术雷达

基于工具使用频率和架构讨论:
1. 构建个人技术雷达，分类为:
   - Adopt: 高频使用且跨多项目
   - Trial: 近期开始使用
   - Assess: 讨论过但未广泛使用
   - Hold: 频率在下降
2. 用 markdown 表格展示
3. 分析技术栈的广度和深度

## 数据
{}"#,
            truncate(&ctx, MAX_ROUTE_CONTEXT)
        ),
    }
}

fn build_ai_collaboration(id: usize, cluster: &ClusterResult) -> AnalysisRoute {
    let stats = &cluster.global_stats;
    let mut ctx = "全局协作模式分布:\n".to_string();
    let mut modes: Vec<_> = stats.collaboration_modes.iter().collect();
    modes.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    for (mode, count) in &modes {
        ctx.push_str(&format!("  {}: {}\n", mode, count));
    }

    ctx.push_str("\nAI 相关摩擦:\n");
    for (name, _) in stats.project_ranking.iter().take(10) {
        if let Some(p) = cluster.projects.get(name) {
            for f in p.frictions.iter().take(8) {
                ctx.push_str(&format!("- [{}] {}\n", name, f));
            }
        }
        if ctx.chars().count() > MAX_ROUTE_CONTEXT {
            break;
        }
    }

    AnalysisRoute {
        id,
        title: "AI 协作效能".to_string(),
        prompt: format!(
            r#"## 分析任务: AI 协作效能

基于协作模式和摩擦数据:
1. 协作模式光谱: 各模式占比和适用性
2. AI 导致的摩擦类型: 方向错误、代码质量、理解偏差等
3. 有效协作的模式特征
4. 给出 3-5 条可操作的 AI 协作优化建议

## 数据
{}"#,
            truncate(&ctx, MAX_ROUTE_CONTEXT)
        ),
    }
}

fn build_workflow_patterns(id: usize, cluster: &ClusterResult) -> AnalysisRoute {
    let stats = &cluster.global_stats;
    let mut ctx = "项目活跃度排名:\n".to_string();
    for (name, count) in stats.project_ranking.iter().take(20) {
        ctx.push_str(&format!("  {}: {} sessions\n", name, count));
    }
    ctx.push_str(&format!("\n总项目数: {}\n", stats.project_ranking.len()));

    let big = stats
        .project_ranking
        .iter()
        .filter(|(_, c)| *c >= 10)
        .count();
    let medium = stats
        .project_ranking
        .iter()
        .filter(|(_, c)| *c >= 3 && *c < 10)
        .count();
    let small = stats.project_ranking.iter().filter(|(_, c)| *c < 3).count();
    ctx.push_str(&format!(
        "大项目(>=10): {}, 中项目(3-9): {}, 小项目(<3): {}\n",
        big, medium, small
    ));

    AnalysisRoute {
        id,
        title: "工作流与时间模式".to_string(),
        prompt: format!(
            r#"## 分析任务: 工作流与注意力分配

基于项目分布数据:
1. 注意力分配: 时间主要投在哪些项目
2. 探索/利用比: 新项目 vs 持续深耕的比例（15-30% 探索为健康）
3. 碎片化程度: 是否在过多项目间切换
4. 深度工作: 哪些项目有持续深入

## 数据
{}"#,
            truncate(&ctx, MAX_ROUTE_CONTEXT)
        ),
    }
}

fn build_project_deep_dive(id: usize, project: &ProjectCluster) -> AnalysisRoute {
    let mut ctx = format!(
        "项目: {} ({} sessions, {} decisions, {} bugs)\n\n",
        project.project_name,
        project.session_count,
        project.decision_titles.len(),
        project.bugfix_titles.len()
    );

    ctx.push_str("会话摘要:\n");
    for excerpt in project.summary_excerpts.iter().take(10) {
        ctx.push_str(&format!("{}\n\n", excerpt));
    }

    ctx.push_str("关键决策:\n");
    for d in project.decision_titles.iter().take(30) {
        ctx.push_str(&format!("- {}\n", d));
    }

    ctx.push_str("\nBug 修复:\n");
    for b in project.bugfix_titles.iter().take(20) {
        ctx.push_str(&format!("- {}\n", b));
    }

    if !project.patterns.is_empty() {
        ctx.push_str("\n模式:\n");
        for p in project.patterns.iter().take(10) {
            ctx.push_str(&format!("- {}\n", p));
        }
    }

    AnalysisRoute {
        id,
        title: format!("{} 专项分析", project.project_name),
        prompt: format!(
            r#"## 分析任务: {} 项目深度分析

对这个项目做详细技术叙事:
1. 项目目标和解决的问题
2. 关键技术成就
3. 架构和设计选择
4. 主要痛点和 bug 模式
5. 改进建议

## 数据
{}"#,
            project.project_name,
            truncate(&ctx, MAX_ROUTE_CONTEXT)
        ),
    }
}

fn build_knowledge_network(id: usize, cluster: &ClusterResult) -> AnalysisRoute {
    let mut ctx = String::new();
    for (name, _) in cluster.global_stats.project_ranking.iter().take(15) {
        if let Some(p) = cluster.projects.get(name) {
            if p.knowledge_gained.is_empty() {
                continue;
            }
            ctx.push_str(&format!("## {} 知识获取\n", name));
            for k in p.knowledge_gained.iter().take(10) {
                ctx.push_str(&format!("- {}\n", k));
            }
            ctx.push('\n');
        }
        if ctx.chars().count() > MAX_ROUTE_CONTEXT {
            break;
        }
    }

    AnalysisRoute {
        id,
        title: "知识网络".to_string(),
        prompt: format!(
            r#"## 分析任务: 知识网络与学习主题

从知识获取数据中:
1. 识别主要知识领域和主题聚类
2. 跨项目的知识复用模式
3. 知识盲区（哪些领域有活动但知识获取少）
4. 学习深度评估

## 数据
{}"#,
            truncate(&ctx, MAX_ROUTE_CONTEXT)
        ),
    }
}

fn build_friction_deep_dive(id: usize, cluster: &ClusterResult) -> AnalysisRoute {
    let mut ctx = String::new();
    for (name, _) in cluster.global_stats.project_ranking.iter().take(15) {
        if let Some(p) = cluster.projects.get(name) {
            if p.frictions.is_empty() {
                continue;
            }
            ctx.push_str(&format!("## {} 阻力\n", name));
            for f in &p.frictions {
                ctx.push_str(&format!("- {}\n", f));
            }
            ctx.push('\n');
        }
        if ctx.chars().count() > MAX_ROUTE_CONTEXT {
            break;
        }
    }

    AnalysisRoute {
        id,
        title: "摩擦深度分析".to_string(),
        prompt: format!(
            r#"## 分析任务: 摩擦与阻力深度分析

从所有项目的阻力数据中:
1. 按类型分类: 环境问题、AI 误判、配置错误、架构不清等
2. 反复出现的模式（跨项目的共性摩擦）
3. 可预防 vs 不可避免的摩擦比例
4. 同一要求被重复纠正或返工的例子：按归因规则分为用户事前未说明 / 用户已说明但 Agent 违背 / 主体不明，并写出引用的 [主体] 标签
5. 给出 5 条可操作的预防建议

## 数据
{}"#,
            truncate(&ctx, MAX_ROUTE_CONTEXT)
        ),
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let original_chars = text.chars().count();
    if original_chars <= max_chars {
        return text.to_string();
    }
    let mut result = String::new();
    let mut used_chars = 0usize;
    for line in text.lines() {
        let line_chars = line.chars().count();
        if used_chars + line_chars + 1 > max_chars {
            result.push_str(&format!("\n... (截断，原始 {} 字符)", original_chars));
            break;
        }
        result.push_str(line);
        result.push('\n');
        used_chars += line_chars + 1;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{plan_routes, truncate, CognitiveComparison, SessionAttribution};
    use crate::knowledge::{DocumentId, Item, Tag};
    use crate::session::cluster_session_observation_windows;
    use serde_json::json;
    use std::collections::HashMap;

    #[test]
    fn cognitive_route_receives_eligible_case_evidence_from_each_window() {
        fn case(document_id: &str, kind: &str, body: &str) -> Item {
            let mut item = Item::new_observation(body, "");
            item.set_document_id(DocumentId::from(document_id));
            item.set_tags(vec![Tag::new("refine").unwrap(), Tag::new(kind).unwrap()])
                .unwrap();
            item
        }
        fn attribution(item: &Item, field: &str, role: &str, times: &[&str]) -> SessionAttribution {
            let messages: Vec<_> = times
                .iter()
                .enumerate()
                .map(|(i, time)| json!({"id": i+1, "role": role, "event_time": time}))
                .collect();
            let ids: Vec<_> = (1..=messages.len()).collect();
            let observation = if field == "project_progress" {
                json!({"item_id": item.id().as_str(), "facets": "all"})
            } else {
                json!({"item_id": item.id().as_str(), "field": field, "index": 0})
            };
            SessionAttribution::from_projection_evidence(&json!({
                "source_messages": messages,
                "facets": [{"field": field, "index": 0, "message_ids": ids}],
                "observations": [observation],
            }))
            .unwrap()
        }
        let mut summary = Item::new_observation("已完成候选包构建", "");
        summary.set_content("进展:\n- 新候选包真机验收待完成");
        summary.set_document_id(DocumentId::from("progress-doc"));
        summary.set_tags(vec![Tag::new("refine").unwrap()]).unwrap();
        let current = [
            case(
                "current-doc",
                "bugfix",
                "[主体: 仅 Agent 消息] 实际运行复验",
            ),
            summary,
        ];
        let previous = [
            case(
                "previous-doc",
                "decision",
                "[主体: 仅一条用户原话] 先核对实际运行版本",
            ),
            case("foreign-doc", "decision", "非会话材料"),
            case("late-doc", "decision", "跨过前期截止时间的对话"),
            case("unknown-doc", "decision", "未经证据标注的回溯片段"),
        ];
        let sources = [
            ("current-doc".to_string(), "codex-session".to_string()),
            ("progress-doc".to_string(), "codex-session".to_string()),
            (
                "previous-doc".to_string(),
                "claude-code-session".to_string(),
            ),
            ("foreign-doc".to_string(), "manual-notes".to_string()),
            ("late-doc".to_string(), "claude-code-session".to_string()),
            ("unknown-doc".to_string(), "claude-code-session".to_string()),
        ]
        .into_iter()
        .collect();
        let cohorts = cluster_session_observation_windows(&[&current, &previous], &sources);
        let mut evidence: HashMap<_, _> = [
            (
                "previous-doc".to_string(),
                attribution(&previous[0], "decisions", "user", &["2026-11-13T09:59:59Z"]),
            ),
            (
                "current-doc".to_string(),
                attribution(
                    &current[0],
                    "bugs_fixed",
                    "assistant",
                    &["2026-11-13T10:00:00Z"],
                ),
            ),
            (
                "late-doc".to_string(),
                attribution(
                    &previous[2],
                    "decisions",
                    "user",
                    &["2026-11-13T09:59:00Z", "2026-11-13T10:00:00Z"],
                ),
            ),
        ]
        .into_iter()
        .collect();
        evidence.insert(
            "progress-doc".to_string(),
            attribution(
                &current[1],
                "project_progress",
                "assistant",
                &["2026-11-13T10:00:00Z"],
            ),
        );
        let comparison = || {
            CognitiveComparison::from_bounds(
                Some(&cohorts[1]),
                Some("2026-11-06T10:00:00Z".parse().unwrap()),
                Some("2026-11-13T10:00:00Z".parse().unwrap()),
                "2026-11-20T10:00:00Z".parse().unwrap(),
            )
        };
        let combined = plan_routes(&cohorts[0], comparison(), &evidence);
        let track = &combined.iter().find(|route| route.id == 4).unwrap().prompt;
        assert!(track.contains("前一等长窗口 决策 [会话文档: previous-doc] [主体: 仅一条用户原话]"));
        assert!(track.contains("本期 修复记录 [会话文档: current-doc]"));
        assert!(track.contains("本期 进展 [会话文档: progress-doc] 新候选包真机验收待完成"));
        assert!(combined[0]
            .prompt
            .contains("进展记录：新候选包真机验收待完成"));
        assert!(!track.contains("foreign-doc"));
        assert!(!track.contains("late-doc"));
        assert!(!track.contains("unknown-doc"));
        assert!(!combined[0].prompt.contains("previous-doc"));
        evidence.insert(
            "progress-doc".to_string(),
            attribution(
                &current[1],
                "project_progress",
                "assistant",
                &["2026-11-20T10:00:00Z"],
            ),
        );
        let cross_boundary = plan_routes(&cohorts[0], comparison(), &evidence);
        assert!(!cross_boundary[3].prompt.contains("新候选包真机验收待完成"));
        let snapshot = plan_routes(&cohorts[0], None, &evidence);
        assert!(!snapshot[3].prompt.contains("## 跨期候选"));
    }

    #[test]
    fn truncate_counts_unicode_characters_not_utf8_bytes() {
        let text = "中文一行\n中文二行\n中文三行";
        let truncated = truncate(text, 12);
        assert!(truncated.contains("中文一行"));
        assert!(truncated.contains("中文二行"));
    }
}
