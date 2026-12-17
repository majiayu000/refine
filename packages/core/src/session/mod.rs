//! 会话分析模块
//!
//! 从 Claude Code / Codex 会话中提取认知观测

mod aggregation;
mod analysis_routes;
mod attribution;
mod chunking;
mod clustering;
mod discovery;
mod evidence;
mod experiment_card;
mod facet_sections;
mod facets;
mod filter;
mod parser;
mod prescription;
mod project_identity;
mod project_identity_value;
mod remem_archive;
mod report;
mod source_cohort;
mod types;

pub use aggregation::{aggregate_observations, format_report, AggregationReport};
pub use analysis_routes::{plan_routes, AnalysisRoute, CognitiveComparison};
pub use attribution::{
    annotate_observations, SessionAttribution, SpeakerPattern, ATTRIBUTION_RULES,
};
pub use chunking::{chunk_session, needs_chunking, SessionChunk};
pub use clustering::{
    cluster_observation_windows, cluster_observations, cluster_observations_with_resolver,
    eligible_observations, ClusterResult, DataQualityStats, GlobalStats, ProjectCluster,
};
pub use discovery::{discover_sessions, discover_sessions_in, DiscoveredSession};
pub use evidence::{
    prune_unknown_evidence_ids, session_projection_evidence, validate_facet_evidence, FacetEvidence,
};
pub use experiment_card::{
    experiment_card_action, experiment_card_signal, extract_experiment_card, EXPERIMENT_CARD_URL,
};
pub use facets::{
    build_facet_prompt, facet_recipe_identity, facet_request_bytes, facets_to_items,
    facets_to_items_with_mode, facets_to_items_with_mode_and_identity, parse_facet_response,
    FacetResponse, FACET_REQUEST_FRAMING_BYTES, FACET_REQUEST_MAX_BYTES, FACET_SYSTEM_PROMPT,
};
pub use filter::{
    filter_sessions, is_looper_scheduled_skill_first_user_message,
    is_looper_scheduled_skill_session, passes_filter, FilterConfig,
};
pub use parser::{parse_session_content, parse_session_file};
pub use prescription::{build_prescription_prompt, PRESCRIPTION_SYSTEM_PROMPT};
pub use project_identity::ProjectIdentityResolver;
pub use remem_archive::{
    count_raw_phrase, is_missing_remem_executable, is_remem_process_output_overflow,
    is_remem_process_timeout, is_remem_snapshot_drift, load_commit_context,
    load_remem_document_content, load_remem_session, load_remem_session_summaries,
    remem_hydration_failure_message, remem_snapshot_hash, CommitContext, CommitDiscussion,
    CommitMessage, PhraseHits, RememSession, RememSessionSummary, SnapshotDrift,
};
pub use report::{
    attach_experiment_review, build_final_prompt, build_final_prompt_with_delta,
    build_final_prompt_with_delta_and_budget, build_growth_prompt, format_data_quality_stats,
    merge_route_results, merge_route_results_with_budget, CoverageNote, ReportGuidance,
    RouteResult, INSIGHTS_SYSTEM_PROMPT, ROUTE_SYSTEM_PROMPT,
};
pub use source_cohort::{
    cluster_session_observation_windows, cluster_session_observations,
    is_supported_session_document_source, portrait_session_observation_windows,
    portrait_session_observations, PortraitGlobalStats, PortraitSessionCohort,
    SessionCohortCluster, SUPPORTED_SESSION_DOCUMENT_SOURCES,
};
pub use types::{
    MessageProvenance, MessageRole, Session, SessionMessage, SessionMeta, SessionMode,
    SessionSource, SourceMessageReference,
};
