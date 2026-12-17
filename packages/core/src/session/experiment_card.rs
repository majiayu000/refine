//! The weekly experiment card: the hypothesis and experiment sections a
//! weekly report proposes, and the fields motd and the next review read.

/// Active experiment card, shown by `mirror motd` and carried through its seven-day window.
pub const EXPERIMENT_CARD_URL: &str = "insights-v2://experiment/latest";

pub(super) const CARD_START: &str = "### 本周认知假设";
pub(super) const EXPERIMENT_START: &str = "### 本周实验";

/// The hypothesis + experiment sections of a weekly report.
pub fn extract_experiment_card(report: &str) -> Option<String> {
    let lines: Vec<&str> = report.lines().collect();
    let start = lines.iter().position(|line| line.trim() == CARD_START)?;
    let hypothesis = &lines[start + 1..];
    // Any new heading ends each section, even when the model omits the usual
    // following heading. Never pull an unrelated action into next week.
    let is_heading = |line: &&str| {
        let line = line.trim_start();
        line.starts_with("# ") || line.starts_with("## ") || line.starts_with("### ")
    };
    let experiment = hypothesis.iter().position(is_heading)?;
    if hypothesis[experiment].trim() != EXPERIMENT_START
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

#[cfg(test)]
mod tests {
    use super::*;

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
        let card = "### 本周认知假设\nA\n### 本周实验\n#### 步骤\n- **做法**: B";
        for next in ["## 本期变化", "# 附录", "### 其他"] {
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
            "### 本周认知假设\n假设",
            "### 本周实验\n做法\n### 本周认知假设\n假设",
            "### 本周认知假设\n假设\n## 附录\n补充\n### 本周实验\n做法",
            "正文提到 ### 本周认知假设\n假设\n### 本周实验\n做法",
        ] {
            assert!(extract_experiment_card(report).is_none(), "{report}");
        }
    }
}
