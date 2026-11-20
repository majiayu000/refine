use anyhow::{ensure, Context, Result};
use refine_core::infra::{llm_with_retry_policy_for, LlmClient, LlmRetryPolicy};
use refine_core::session::{build_growth_prompt, ReportGuidance, INSIGHTS_SYSTEM_PROMPT};
use std::sync::Arc;

const FINAL_REPORT_REQUEST_TIMEOUT_MILLIS: u64 = 300_000;
const FINAL_REPORT_MAX_OUTPUT_TOKENS: u64 = 8_192;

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
