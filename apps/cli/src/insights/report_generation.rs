use anyhow::{ensure, Context, Result};
use refine_core::infra::{llm_with_retry_policy_for, LlmClient, LlmRetryPolicy};
use refine_core::session::{
    build_growth_prompt, ClusterResult, ReportGuidance, INSIGHTS_SYSTEM_PROMPT,
};
use std::sync::Arc;

const FINAL_REPORT_REQUEST_TIMEOUT_MILLIS: u64 = 300_000;
const FINAL_REPORT_MAX_OUTPUT_TOKENS: u64 = 8_192;

pub(super) fn progress_context(cluster: &ClusterResult) -> String {
    let mut context = String::new();
    for (name, _) in cluster.global_stats.project_ranking.iter().take(10) {
        let Some(project) = cluster.projects.get(name) else {
            continue;
        };
        let mut project_context = String::new();
        let mut remaining = 1_000;
        for entry in project
            .summary_excerpts
            .iter()
            .take(3)
            .flat_map(|summary| summary.lines())
            .filter_map(|line| line.strip_prefix("进展记录："))
        {
            let size = entry.chars().count() + 3;
            if size <= remaining {
                project_context.push_str("- ");
                project_context.push_str(entry);
                project_context.push('\n');
                remaining -= size;
            }
        }
        if !project_context.is_empty() {
            context.push_str(&format!("### {name}\n{project_context}\n"));
        }
    }
    if context.is_empty() {
        context
    } else {
        format!("## 会话进展摘录（项目内抽样）\n{context}")
    }
}

fn final_report_retry_policy() -> LlmRetryPolicy {
    LlmRetryPolicy {
        request_timeout_millis: FINAL_REPORT_REQUEST_TIMEOUT_MILLIS,
        max_output_tokens: Some(FINAL_REPORT_MAX_OUTPUT_TOKENS),
        ..LlmRetryPolicy::default()
    }
}

pub(super) async fn generate(
    client: &Arc<dyn LlmClient>,
    weekly_prompt: &str,
    analysis: &str,
    guidance: ReportGuidance,
) -> Result<String> {
    let mut report = complete_part(client, "insights.final", weekly_prompt)
        .await
        .context("本周复盘生成失败，分析结果已留在 checkpoint")?;
    if guidance != ReportGuidance::Omit {
        ensure!(
            !report.lines().any(|line| line.trim() == "## L4 成长处方"),
            "本周复盘提前生成了 L4，分析结果已留在 checkpoint"
        );
        println!("本周复盘完成，展开成长处方...");
        let growth_prompt = build_growth_prompt(&report, analysis, guidance);
        let growth = complete_part(client, "insights.growth", &growth_prompt)
            .await
            .context("成长处方生成失败，分析结果已留在 checkpoint")?;
        let growth = growth.trim();
        ensure!(
            growth.lines().next() == Some("## L4 成长处方"),
            "成长处方须从 L4 标题开始，分析结果已留在 checkpoint"
        );
        report.push_str("\n\n");
        report.push_str(growth);
    }
    Ok(report)
}

async fn complete_part(
    client: &Arc<dyn LlmClient>,
    operation: &str,
    prompt: &str,
) -> Result<String> {
    Ok(llm_with_retry_policy_for(
        client,
        operation,
        prompt,
        INSIGHTS_SYSTEM_PROMPT,
        final_report_retry_policy(),
        |attempt, max_retries, delay_secs, _| {
            eprintln!("    ⏳ {operation} 重试 ({attempt}/{max_retries}) 等待 {delay_secs}s");
        },
    )
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesis_supports_both_detailed_report_parts() {
        let policy = final_report_retry_policy();
        assert_eq!(policy.request_timeout_millis, 300_000);
        assert_eq!(policy.max_output_tokens, Some(8_192));
    }
}
