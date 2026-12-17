use chrono::{DateTime, Utc};
use clap::{Parser, Subcommand, ValueEnum};
use std::fmt;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum IngestProvider {
    Auto,
    Remem,
    Local,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum ReprocessMode {
    /// Rebuild projections with a missing or different extraction recipe.
    Stale,
    /// Rebuild even projections already produced by the current recipe.
    All,
}

impl IngestProvider {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Remem => "remem",
            Self::Local => "local",
        }
    }
}

impl fmt::Display for IngestProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Parser)]
#[command(name = "refine")]
#[command(about = "智能知识复用引擎 - 从 AI 对话中提炼知识", long_about = None)]
#[command(version)]
pub struct Cli {
    /// 数据库路径（默认使用与 server/desktop 相同的统一路径）
    #[arg(long)]
    pub db: Option<String>,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum CognitivePortraitCommands {
    /// Collect a versioned current/previous evidence bundle without an LLM.
    Collect {
        /// Equal current/previous rolling window length.
        #[arg(long, default_value = "90")]
        period: usize,
        /// Fixed RFC3339 cutoff; defaults to the current UTC time.
        #[arg(long)]
        cutoff: Option<String>,
        /// Destination JSON bundle.
        #[arg(long)]
        output: PathBuf,
    },
    /// Validate a candidate portrait against its deterministic bundle.
    Validate {
        /// Versioned collector bundle.
        #[arg(long)]
        bundle: PathBuf,
        /// Candidate portrait markdown.
        #[arg(long)]
        portrait: PathBuf,
        /// Optional previous portrait for novelty/repetition checks.
        #[arg(long)]
        previous: Option<PathBuf>,
        /// Destination quality report JSON (written on pass and failure).
        #[arg(long)]
        output: PathBuf,
    },
}

#[derive(Subcommand)]
pub enum Commands {
    /// 从对话中提炼知识
    Extract {
        /// 从标准输入读取
        #[arg(long)]
        stdin: bool,
    },
    /// 搜索知识
    Search {
        /// 搜索关键词
        query: String,
        /// 限制结果数量
        #[arg(short, long, default_value = "10")]
        limit: usize,
    },
    /// 列出所有知识
    List {
        /// 按类型过滤 (knowledge, skill, snippet)
        #[arg(short, long)]
        r#type: Option<String>,
        /// 限制数量
        #[arg(short, long, default_value = "20")]
        limit: usize,
    },
    /// 显示知识详情
    Show {
        /// 知识 ID
        id: String,
    },
    /// 删除知识
    Delete {
        /// 知识 ID
        id: String,
    },
    /// 添加知识
    Add {
        /// 标题
        #[arg(short, long)]
        title: String,
        /// 摘要
        #[arg(short, long)]
        summary: String,
        /// 类型 (knowledge, skill, snippet)
        #[arg(long, default_value = "knowledge")]
        r#type: String,
    },
    /// 列出所有文档
    Docs {
        /// 限制数量
        #[arg(short, long, default_value = "20")]
        limit: usize,
    },
    /// 显示文档详情及关联知识
    DocShow {
        /// 文档 ID
        id: String,
    },
    /// 从 AI 编程会话中提取认知观测
    IngestSessions {
        /// 按新到旧限制扫描的 Remem 摘要数量（过滤前），与 --latest 互斥
        #[arg(short, long, conflicts_with = "latest")]
        limit: Option<usize>,
        /// 从新到旧选择最多 N 个通过去重、质量与隔离检查的待处理会话
        #[arg(long, conflicts_with = "limit")]
        latest: Option<usize>,
        /// 仅预览，不实际处理
        #[arg(long)]
        dry_run: bool,
        /// Explicitly retry sessions previously quarantined for deterministic provider rejection.
        #[arg(long)]
        retry_quarantined: bool,
        /// 有界重提炼；默认 stale 仅重算旧配方，all 强制重算，必须指定 --latest N
        #[arg(long, value_enum, num_args = 0..=1, default_missing_value = "stale", require_equals = true, requires = "latest", conflicts_with = "limit")]
        reprocess: Option<ReprocessMode>,
    },
    /// 查看会话旧观测/人工修订的归档版本（不会拉取原文或调用 LLM）
    ProjectionHistory {
        document_id: String,
        #[arg(long, default_value = "20")]
        limit: usize,
    },
    /// 生成认知洞察报告
    Insights {
        /// 分析最近 N 天并比较前一等长窗口（默认 7 天）
        #[arg(short, long, conflicts_with = "all")]
        period: Option<usize>,
        /// 显式生成全历史 snapshot；不输出跨期趋势
        #[arg(long, conflicts_with = "period")]
        all: bool,
        /// 生成 L4 处方（需要 LLM）
        #[arg(long)]
        prescription: bool,
        /// 上一步导入的瞬态失败数，写入报告的数据覆盖说明
        #[arg(long, requires = "ingest_quarantined")]
        ingest_failed: Option<usize>,
        /// 上一步导入中本次相关的隔离数，写入报告的数据覆盖说明
        #[arg(long, requires = "ingest_failed")]
        ingest_quarantined: Option<usize>,
        /// 上一步导入报告未完成但计数读不出；报告写明采集不完整
        #[arg(long, conflicts_with_all = ["ingest_failed", "ingest_quarantined"])]
        ingest_incomplete: bool,
        /// 补跑漏掉的一期：窗口截止于这个 RFC3339 时刻（如 2026-11-29T09:00:00+08:00）；补跑不复查也不更新实验卡片
        #[arg(long, conflicts_with = "all", value_parser = parse_until)]
        until: Option<DateTime<Utc>>,
    },
    /// Deterministic cognitive portrait data and quality operations.
    CognitivePortrait {
        #[command(subcommand)]
        command: CognitivePortraitCommands,
    },
    /// Check the full-text index against the items table and rebuild it if it fails (daily refresh).
    CheckSearchIndex,
    /// Audit historical session observations that have no Document link.
    AuditItemLinks {
        /// Expected deployed detached-row baseline; requires --cutoff.
        #[arg(long)]
        baseline_detached_count: Option<u64>,
        /// RFC3339 deployment cutoff; requires --baseline-detached-count.
        #[arg(long)]
        cutoff: Option<String>,
    },
    /// Repair the exact historical shadow-Document-ID subset (dry-run by default).
    RepairItemLinks {
        /// Immutable historical SQLite evidence file.
        #[arg(long)]
        evidence: String,
        /// Expected SHA-256 of the evidence file.
        #[arg(long)]
        evidence_sha256: String,
        /// Apply the proven plan. Without this flag, no file is changed.
        #[arg(long)]
        apply: bool,
        /// New SQLite backup path. Required with --apply and must not exist.
        #[arg(long)]
        backup: Option<String>,
    },
    /// 搜索文档原文
    DocSearch {
        /// 搜索关键词
        query: String,
        /// 限制结果数量
        #[arg(short, long, default_value = "10")]
        limit: usize,
    },
    /// Removed — use 'mirror dashboard' instead
    #[command(hide = true)]
    Growth,
    /// Removed — use 'mirror score' instead
    #[command(hide = true)]
    Explore,
    /// Removed — use 'mirror score' instead
    #[command(hide = true)]
    DeepInquiry,
}

impl Commands {
    pub(crate) fn is_read_only_preview(&self) -> bool {
        matches!(
            self,
            Self::IngestSessions { dry_run: true, .. }
                | Self::ProjectionHistory { .. }
                | Self::AuditItemLinks { .. }
                | Self::RepairItemLinks { apply: false, .. }
                | Self::CognitivePortrait {
                    command: CognitivePortraitCommands::Collect { .. }
                }
        )
    }

    pub(crate) fn is_item_link_maintenance(&self) -> bool {
        matches!(
            self,
            Self::AuditItemLinks { .. } | Self::RepairItemLinks { .. }
        )
    }

    pub(crate) fn is_cognitive_portrait_validation(&self) -> bool {
        matches!(
            self,
            Self::CognitivePortrait {
                command: CognitivePortraitCommands::Validate { .. }
            }
        )
    }
}

fn parse_until(raw: &str) -> Result<DateTime<Utc>, String> {
    let until = DateTime::parse_from_rfc3339(raw)
        .map_err(|error| {
            format!("需要带时区的 RFC3339 时刻，如 2026-11-29T09:00:00+08:00: {error}")
        })?
        .with_timezone(&Utc);
    if until >= Utc::now() {
        return Err("--until 必须早于现在；当期请不带 --until 运行".into());
    }
    Ok(until)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ingest_latest(args: &[&str]) -> Option<usize> {
        let cli = Cli::try_parse_from(args).expect("CLI arguments should parse");
        let Commands::IngestSessions { latest, .. } = cli.command else {
            panic!("expected ingest-sessions command");
        };
        latest
    }

    #[test]
    fn ingest_sessions_has_one_remem_source_and_accepts_latest_bound() {
        assert_eq!(ingest_latest(&["refine", "ingest-sessions"]), None);
        assert_eq!(
            ingest_latest(&["refine", "ingest-sessions", "--latest", "200"]),
            Some(200)
        );
    }

    #[test]
    fn ingest_sessions_rejects_removed_direct_scan_switches() {
        for removed in ["--provider", "--source", "--legacy-local-scan"] {
            assert!(Cli::try_parse_from(["refine", "ingest-sessions", removed, "local"]).is_err());
        }
    }

    #[test]
    fn reprocessing_requires_an_explicit_final_selection_bound() {
        assert!(Cli::try_parse_from(["refine", "ingest-sessions", "--reprocess"]).is_err());
        assert!(
            Cli::try_parse_from(["refine", "ingest-sessions", "--reprocess", "--limit", "10"])
                .is_err()
        );
        for argument in ["--reprocess", "--reprocess=all"] {
            let cli = Cli::try_parse_from([
                "refine",
                "ingest-sessions",
                argument,
                "--latest",
                "10",
                "--dry-run",
            ])
            .unwrap();
            assert!(cli.command.is_read_only_preview());
            let Commands::IngestSessions { reprocess, .. } = cli.command else {
                panic!("expected ingest");
            };
            assert_eq!(
                reprocess,
                Some(if argument == "--reprocess" {
                    ReprocessMode::Stale
                } else {
                    ReprocessMode::All
                })
            );
        }
    }

    #[test]
    fn insights_requires_explicit_all_for_full_history() {
        let cli = Cli::try_parse_from(["refine", "insights"]).unwrap();
        let Commands::Insights { period, all, .. } = cli.command else {
            panic!("expected insights");
        };
        assert_eq!(period.unwrap_or(7), 7);
        assert!(!all);

        let cli = Cli::try_parse_from(["refine", "insights", "--all"]).unwrap();
        let Commands::Insights { all, .. } = cli.command else {
            panic!("expected insights");
        };
        assert!(all);
        assert!(Cli::try_parse_from(["refine", "insights", "--all", "--period", "7"]).is_err());
    }

    #[test]
    fn insights_ingest_counts_come_as_a_pair() {
        let cli = Cli::try_parse_from([
            "refine",
            "insights",
            "--ingest-failed",
            "5",
            "--ingest-quarantined",
            "3",
        ])
        .unwrap();
        let Commands::Insights {
            ingest_failed,
            ingest_quarantined,
            ..
        } = cli.command
        else {
            panic!("expected insights");
        };
        assert_eq!((ingest_failed, ingest_quarantined), (Some(5), Some(3)));
        assert!(Cli::try_parse_from(["refine", "insights", "--ingest-failed", "5"]).is_err());
    }

    #[test]
    fn insights_until_is_a_past_rfc3339_time_and_excludes_all() {
        let cli =
            Cli::try_parse_from(["refine", "insights", "--until", "2026-11-29T09:00:00+08:00"])
                .unwrap();
        let Commands::Insights { until, .. } = cli.command else {
            panic!("expected insights");
        };
        assert_eq!(until.unwrap().to_rfc3339(), "2026-11-29T01:00:00+00:00");

        for bad in [
            vec!["refine", "insights", "--until", "2026-11-29"],
            vec!["refine", "insights", "--until", "2999-01-01T00:00:00Z"],
            vec![
                "refine",
                "insights",
                "--all",
                "--until",
                "2026-11-29T09:00:00+08:00",
            ],
        ] {
            assert!(Cli::try_parse_from(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn insights_ingest_incomplete_excludes_counts() {
        let cli = Cli::try_parse_from(["refine", "insights", "--ingest-incomplete"]).unwrap();
        let Commands::Insights {
            ingest_incomplete, ..
        } = cli.command
        else {
            panic!("expected insights");
        };
        assert!(ingest_incomplete);
        assert!(Cli::try_parse_from([
            "refine",
            "insights",
            "--ingest-incomplete",
            "--ingest-failed",
            "1",
            "--ingest-quarantined",
            "0",
        ])
        .is_err());
    }

    #[test]
    fn cognitive_portrait_collect_defaults_to_rolling_ninety_days() {
        let cli = Cli::try_parse_from([
            "refine",
            "cognitive-portrait",
            "collect",
            "--output",
            "bundle.json",
        ])
        .unwrap();
        let Commands::CognitivePortrait {
            command:
                CognitivePortraitCommands::Collect {
                    period,
                    cutoff,
                    output,
                },
        } = cli.command
        else {
            panic!("expected cognitive portrait collect");
        };
        assert_eq!(period, 90);
        assert!(cutoff.is_none());
        assert_eq!(output, PathBuf::from("bundle.json"));
    }

    #[test]
    fn cognitive_portrait_validate_is_storage_independent() {
        let cli = Cli::try_parse_from([
            "refine",
            "cognitive-portrait",
            "validate",
            "--bundle",
            "bundle.json",
            "--portrait",
            "portrait.md",
            "--output",
            "quality.json",
        ])
        .unwrap();
        assert!(cli.command.is_cognitive_portrait_validation());
        assert!(!cli.command.is_item_link_maintenance());
    }
}
