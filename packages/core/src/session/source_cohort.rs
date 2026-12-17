use super::clustering::{
    cluster_observations_with_resolver, is_pending_curation, ClusterResult, DataQualityStats,
};
use super::project_identity::{ProjectIdentityResolver, ProjectResolution};
use crate::knowledge::{Item, ItemType};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

pub const SUPPORTED_SESSION_DOCUMENT_SOURCES: &[&str] = &[
    "claude-code-session",
    "codex-session",
    "cursor-session",
    "remem-raw-session",
];

/// A clustering result plus source-validated evidence with pending human
/// corrections removed. Exclusion counts retain the complete input contract.
#[derive(Debug)]
pub struct SessionCohortCluster {
    pub cluster: ClusterResult,
    pub cohort_items: Vec<Item>,
}

/// Cognitive portrait statistics without cloning transcripts or retaining
/// qualitative section values. Projects are aligned with `eligible_items`.
#[derive(Debug)]
pub struct PortraitSessionCohort<'a> {
    pub eligible_items: Vec<&'a Item>,
    pub item_projects: Vec<String>,
    pub global_stats: PortraitGlobalStats,
    pub data_quality: DataQualityStats,
    pub untagged_count: usize,
}

#[derive(Debug)]
pub struct PortraitGlobalStats {
    pub total_sessions: usize,
    pub total_decisions: usize,
    pub total_bugfixes: usize,
    pub total_summaries: usize,
    pub cognitive_levels: HashMap<String, usize>,
    pub collaboration_modes: HashMap<String, usize>,
    pub project_ranking: Vec<(String, usize)>,
}

pub fn is_supported_session_document_source(source: &str) -> bool {
    SUPPORTED_SESSION_DOCUMENT_SOURCES.contains(&source)
}

/// Fail closed on observations linked to non-session documents or unknown
/// session providers. Detached observations stay in the input so the existing
/// data-quality contract can expose them.
pub fn cluster_session_observations(
    items: &[Item],
    document_sources: &HashMap<String, String>,
) -> SessionCohortCluster {
    let (cohort_items, excluded_observations) = source_validated_items(items, document_sources);
    let resolver = ProjectIdentityResolver::from_observation_windows(&[&cohort_items]);
    build_session_cohort(cohort_items, excluded_observations, &resolver)
}

/// Cluster comparison windows with one project identity resolver built over
/// their combined, source-validated cohorts.
pub fn cluster_session_observation_windows(
    windows: &[&[Item]],
    document_sources: &HashMap<String, String>,
) -> Vec<SessionCohortCluster> {
    let prepared: Vec<(Vec<Item>, usize)> = windows
        .iter()
        .map(|items| source_validated_items(items, document_sources))
        .collect();
    let cohort_windows: Vec<&[Item]> = prepared.iter().map(|(items, _)| items.as_slice()).collect();
    let resolver = ProjectIdentityResolver::from_observation_windows(&cohort_windows);

    prepared
        .into_iter()
        .map(|(items, excluded)| build_session_cohort(items, excluded, &resolver))
        .collect()
}

fn build_session_cohort(
    mut cohort_items: Vec<Item>,
    excluded_observations: usize,
    resolver: &ProjectIdentityResolver,
) -> SessionCohortCluster {
    let mut cluster = cluster_observations_with_resolver(&cohort_items, resolver);
    cluster.data_quality.input_observations += excluded_observations;
    cluster.data_quality.linked_observations += excluded_observations;
    cluster.data_quality.source_excluded_observations = excluded_observations;
    debug_assert_eq!(
        cluster.data_quality.input_observations,
        cluster.data_quality.detached_observations
            + cluster.data_quality.mode_excluded_observations
            + cluster.data_quality.source_excluded_observations
            + cluster.data_quality.curation_excluded_observations
            + cluster.data_quality.eligible_observations
    );
    // Consumers may inspect source-valid rows separately from cluster counters.
    // Keep pending edits out of that evidence too, after recording their bucket.
    cohort_items.retain(|item| !is_pending_curation(item));
    SessionCohortCluster {
        cluster,
        cohort_items,
    }
}

fn source_validated_items(
    items: &[Item],
    document_sources: &HashMap<String, String>,
) -> (Vec<Item>, usize) {
    let mut excluded_observations = 0usize;
    let cohort_items: Vec<Item> = items
        .iter()
        .filter(|item| item.item_type() == ItemType::Observation)
        .filter_map(|item| match item.document_id() {
            None => Some(item.clone()),
            Some(document_id) => {
                let source = document_sources.get(document_id.as_str());
                if source.is_some_and(|source| is_supported_session_document_source(source)) {
                    Some(item.clone())
                } else {
                    excluded_observations += 1;
                    None
                }
            }
        })
        .collect();
    (cohort_items, excluded_observations)
}

/// Source-aware portrait cohort that retains only O(rows) references and
/// bounded tag/project metadata. Transcript text and section lines are never
/// cloned before the portrait's own bounded projection runs.
pub fn portrait_session_observations<'a>(
    items: &'a [Item],
    document_sources: &HashMap<String, String>,
) -> PortraitSessionCohort<'a> {
    let prepared = prepare_portrait_cohort(items, document_sources);
    let resolver =
        ProjectIdentityResolver::from_eligible_items(prepared.eligible_items.iter().copied());
    build_portrait_cohort(prepared, &resolver)
}

/// Build comparable portrait windows with one collision-aware resolver while
/// retaining #201's reference-only, bounded-memory cohort representation.
pub fn portrait_session_observation_windows<'a>(
    windows: &[&'a [Item]],
    document_sources: &HashMap<String, String>,
) -> Vec<PortraitSessionCohort<'a>> {
    let prepared: Vec<_> = windows
        .iter()
        .map(|items| prepare_portrait_cohort(items, document_sources))
        .collect();
    let resolver = ProjectIdentityResolver::from_eligible_items(
        prepared
            .iter()
            .flat_map(|cohort| cohort.eligible_items.iter().copied()),
    );
    prepared
        .into_iter()
        .map(|cohort| build_portrait_cohort(cohort, &resolver))
        .collect()
}

struct PreparedPortraitCohort<'a> {
    eligible_items: Vec<&'a Item>,
    data_quality: DataQualityStats,
}

fn prepare_portrait_cohort<'a>(
    items: &'a [Item],
    document_sources: &HashMap<String, String>,
) -> PreparedPortraitCohort<'a> {
    let input_observations = items
        .iter()
        .filter(|item| item.item_type() == ItemType::Observation)
        .count();
    let linked_observations = items
        .iter()
        .filter(|item| item.item_type() == ItemType::Observation)
        .filter(|item| item.document_id().is_some())
        .count();
    let detached_observations = input_observations - linked_observations;
    let source_excluded_observations = items
        .iter()
        .filter(|item| item.item_type() == ItemType::Observation)
        .filter_map(|item| item.document_id())
        .filter(|document_id| {
            !document_sources
                .get(document_id.as_str())
                .is_some_and(|source| is_supported_session_document_source(source))
        })
        .count();
    let excluded_document_ids: HashSet<&str> = items
        .iter()
        .filter(|item| item.item_type() == ItemType::Observation)
        .filter(|item| !is_pending_curation(item))
        .filter(|item| {
            item.document_id().is_some_and(|document_id| {
                document_sources
                    .get(document_id.as_str())
                    .is_some_and(|source| is_supported_session_document_source(source))
            }) && item.tags().iter().any(|tag| {
                matches!(
                    tag.as_str(),
                    "session_mode_unattended" | "session_mode_subagent"
                )
            })
        })
        .filter_map(|item| item.document_id().map(|id| id.as_str()))
        .collect();
    let mode_excluded_observations = items
        .iter()
        .filter(|item| item.item_type() == ItemType::Observation)
        .filter(|item| !is_pending_curation(item))
        .filter_map(|item| item.document_id())
        .filter(|document_id| {
            document_sources
                .get(document_id.as_str())
                .is_some_and(|source| is_supported_session_document_source(source))
                && excluded_document_ids.contains(document_id.as_str())
        })
        .count();
    let curation_excluded_observations = items
        .iter()
        .filter(|item| item.item_type() == ItemType::Observation && is_pending_curation(item))
        .filter(|item| {
            item.document_id().is_some_and(|id| {
                document_sources
                    .get(id.as_str())
                    .is_some_and(|source| is_supported_session_document_source(source))
            })
        })
        .count();
    let eligible_items: Vec<&Item> = items
        .iter()
        .filter(|item| item.item_type() == ItemType::Observation)
        .filter(|item| !is_pending_curation(item))
        .filter(|item| {
            item.document_id().is_some_and(|document_id| {
                document_sources
                    .get(document_id.as_str())
                    .is_some_and(|source| is_supported_session_document_source(source))
                    && !excluded_document_ids.contains(document_id.as_str())
            })
        })
        .collect();

    let mut eligible_ids: Vec<&str> = eligible_items
        .iter()
        .map(|item| item.id().as_str())
        .collect();
    eligible_ids.sort_unstable();
    let mut cohort_hasher = Sha256::new();
    for id in eligible_ids {
        cohort_hasher.update(id.as_bytes());
        cohort_hasher.update([0]);
    }
    let data_quality = DataQualityStats {
        input_observations,
        linked_observations,
        detached_observations,
        mode_excluded_observations,
        source_excluded_observations,
        curation_excluded_observations,
        eligible_observations: eligible_items.len(),
        ambiguous_project_alias_observations: 0,
        ambiguous_project_aliases: 0,
        cohort_identity: format!("sha256:{:x}", cohort_hasher.finalize()),
    };
    debug_assert_eq!(
        data_quality.input_observations,
        data_quality.detached_observations
            + data_quality.source_excluded_observations
            + data_quality.curation_excluded_observations
            + data_quality.mode_excluded_observations
            + data_quality.eligible_observations
    );

    PreparedPortraitCohort {
        eligible_items,
        data_quality,
    }
}

fn build_portrait_cohort<'a>(
    prepared: PreparedPortraitCohort<'a>,
    resolver: &ProjectIdentityResolver,
) -> PortraitSessionCohort<'a> {
    let PreparedPortraitCohort {
        eligible_items,
        mut data_quality,
    } = prepared;

    let mut document_projects: HashMap<&str, String> = HashMap::new();
    for item in &eligible_items {
        let tags: Vec<&str> = item.tags().iter().map(|tag| tag.as_str()).collect();
        if let (Some(document_id), Some(ProjectResolution::Canonical(project))) =
            (item.document_id(), resolver.resolve_item(item, &tags))
        {
            document_projects
                .entry(document_id.as_str())
                .and_modify(|existing| {
                    if project < *existing {
                        existing.clone_from(&project);
                    }
                })
                .or_insert(project);
        }
    }
    let mut item_projects = Vec::with_capacity(eligible_items.len());
    let mut project_documents: HashMap<String, HashSet<&str>> = HashMap::new();
    let mut all_documents = HashSet::new();
    let mut cognitive_levels = HashMap::new();
    let mut collaboration_modes = HashMap::new();
    let mut total_decisions = 0usize;
    let mut total_bugfixes = 0usize;
    let mut total_summaries = 0usize;
    let mut untagged_count = 0usize;
    let mut ambiguous_aliases = HashSet::new();
    for item in &eligible_items {
        let tags: Vec<&str> = item.tags().iter().map(|tag| tag.as_str()).collect();
        let own_resolution = resolver.resolve_item(item, &tags);
        if let Some(ProjectResolution::AmbiguousAlias(alias)) = &own_resolution {
            data_quality.ambiguous_project_alias_observations += 1;
            ambiguous_aliases.insert(alias.clone());
        }
        let project = match own_resolution {
            Some(ProjectResolution::Canonical(project)) => Some(project),
            Some(ProjectResolution::AmbiguousAlias(_)) => None,
            None => item
                .document_id()
                .and_then(|id| document_projects.get(id.as_str()).cloned()),
        }
        .unwrap_or_else(|| {
            untagged_count += 1;
            "other".to_string()
        });
        if let Some(document_id) = item.document_id() {
            all_documents.insert(document_id.as_str());
            project_documents
                .entry(project.clone())
                .or_default()
                .insert(document_id.as_str());
        }
        let has_decision = item.tags().iter().any(|tag| tag.as_str() == "decision");
        let has_bugfix = item.tags().iter().any(|tag| tag.as_str() == "bugfix");
        if has_decision {
            total_decisions += 1;
        } else if has_bugfix {
            total_bugfixes += 1;
        } else {
            total_summaries += 1;
            for tag in item.tags() {
                if matches!(
                    tag.as_str(),
                    "novice" | "advanced_beginner" | "competent" | "proficient" | "expert"
                ) {
                    *cognitive_levels
                        .entry(tag.as_str().to_string())
                        .or_default() += 1;
                }
                if matches!(
                    tag.as_str(),
                    "delegation"
                        | "pair_programming"
                        | "review"
                        | "exploration"
                        | "teaching"
                        | "deep_inquiry"
                        | "debugging"
                ) {
                    *collaboration_modes
                        .entry(tag.as_str().to_string())
                        .or_default() += 1;
                }
            }
        }
        item_projects.push(project);
    }
    data_quality.ambiguous_project_aliases = ambiguous_aliases.len();
    let mut project_ranking: Vec<(String, usize)> = project_documents
        .into_iter()
        .map(|(project, documents)| (project, documents.len()))
        .collect();
    project_ranking.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));

    PortraitSessionCohort {
        eligible_items,
        item_projects,
        global_stats: PortraitGlobalStats {
            total_sessions: all_documents.len(),
            total_decisions,
            total_bugfixes,
            total_summaries,
            cognitive_levels,
            collaboration_modes,
            project_ranking,
        },
        data_quality,
        untagged_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::knowledge::{DocumentId, Item, Tag};

    fn linked_observation(id: &str) -> Item {
        let mut item = Item::new_observation(id, id);
        item.set_document_id(DocumentId::from(id));
        item
    }

    #[test]
    fn only_first_class_session_sources_enter_the_cohort() {
        let items = vec![
            linked_observation("claude"),
            linked_observation("codex"),
            linked_observation("remem"),
            linked_observation("grok-knowledge"),
            linked_observation("gemini-knowledge"),
        ];
        let sources = HashMap::from([
            ("claude".into(), "claude-code-session".into()),
            ("codex".into(), "codex-session".into()),
            ("remem".into(), "remem-raw-session".into()),
            ("grok-knowledge".into(), "grok".into()),
            ("gemini-knowledge".into(), "knowledge-document".into()),
        ]);
        let result = cluster_session_observations(&items, &sources);

        assert_eq!(result.cluster.data_quality.input_observations, 5);
        assert_eq!(result.cluster.data_quality.eligible_observations, 3);
        assert_eq!(result.cluster.data_quality.source_excluded_observations, 2);
        assert!(result.cluster.data_quality.is_degraded());
        assert_eq!(result.cohort_items.len(), 3);
    }

    #[test]
    fn pending_curation_has_one_terminal_bucket_and_cannot_exclude_a_current_session() {
        let active = linked_observation("active");
        let mut pending = linked_observation("pending");
        pending.set_document_id(DocumentId::from("active"));
        pending
            .set_tags(vec![
                Tag::new("curation_needs_review").unwrap(),
                Tag::new("session_mode_unattended").unwrap(),
            ])
            .unwrap();
        let mut detached = Item::new_observation("detached", "pending unlinked correction");
        detached
            .set_tags(vec![Tag::new("curation_needs_review").unwrap()])
            .unwrap();
        let mut unsupported = linked_observation("unsupported");
        unsupported
            .set_tags(vec![Tag::new("curation_needs_review").unwrap()])
            .unwrap();
        let mut unattended = linked_observation("unattended");
        unattended
            .set_tags(vec![Tag::new("session_mode_unattended").unwrap()])
            .unwrap();
        let mut pending_in_unattended = linked_observation("pending-unattended");
        pending_in_unattended.set_document_id(DocumentId::from("unattended"));
        pending_in_unattended
            .set_tags(vec![Tag::new("curation_needs_review").unwrap()])
            .unwrap();
        let items = vec![
            active,
            pending,
            detached,
            unsupported,
            unattended,
            pending_in_unattended,
        ];
        let sources = HashMap::from([
            ("active".into(), "codex-session".into()),
            ("unattended".into(), "codex-session".into()),
            ("unsupported".into(), "grok-knowledge".into()),
        ]);
        let full = cluster_session_observations(&items, &sources);
        let portrait = portrait_session_observations(&items, &sources);
        assert_eq!(full.cluster.data_quality, portrait.data_quality);
        let quality = &full.cluster.data_quality;
        assert_eq!(quality.input_observations, 6);
        assert_eq!(quality.detached_observations, 1);
        assert_eq!(quality.source_excluded_observations, 1);
        assert_eq!(quality.curation_excluded_observations, 2);
        assert_eq!(quality.mode_excluded_observations, 1);
        assert_eq!(quality.eligible_observations, 1);
        assert_eq!(full.cluster.global_stats.total_sessions, 1);
        assert_eq!(
            portrait.eligible_items[0].document_id().unwrap().as_str(),
            "active"
        );

        let mut legacy_quality = serde_json::to_value(DataQualityStats::default()).unwrap();
        legacy_quality
            .as_object_mut()
            .unwrap()
            .remove("curation_excluded_observations");
        let restored: DataQualityStats = serde_json::from_value(legacy_quality).unwrap();
        assert_eq!(restored.curation_excluded_observations, 0);
    }

    #[test]
    fn portrait_cohort_matches_full_cluster_without_retaining_transcripts() {
        let mut summary = linked_observation("summary");
        summary
            .set_tags(vec![
                Tag::new("refine").unwrap(),
                Tag::new("competent").unwrap(),
                Tag::new("review").unwrap(),
            ])
            .unwrap();
        summary.set_content("工具:\n- cargo\n知识:\n- bounded projection");
        let mut decision = linked_observation("decision");
        decision.set_document_id(DocumentId::from("summary"));
        decision
            .set_tags(vec![Tag::new("decision").unwrap()])
            .unwrap();
        let mut bugfix = linked_observation("bugfix");
        bugfix
            .set_tags(vec![
                Tag::new("other-project").unwrap(),
                Tag::new("bugfix").unwrap(),
            ])
            .unwrap();
        let mut unattended = linked_observation("unattended");
        unattended
            .set_tags(vec![Tag::new("session_mode_unattended").unwrap()])
            .unwrap();
        let unsupported = linked_observation("unsupported");
        let items = vec![summary, decision, bugfix, unattended, unsupported];
        let sources = HashMap::from([
            ("summary".into(), "codex-session".into()),
            ("bugfix".into(), "claude-code-session".into()),
            ("unattended".into(), "remem-raw-session".into()),
            ("unsupported".into(), "grok-knowledge".into()),
        ]);

        let full = cluster_session_observations(&items, &sources);
        let portrait = portrait_session_observations(&items, &sources);
        assert_eq!(portrait.data_quality, full.cluster.data_quality);
        assert_eq!(
            (
                portrait.global_stats.total_sessions,
                portrait.global_stats.total_decisions,
                portrait.global_stats.total_bugfixes,
                portrait.global_stats.total_summaries,
                portrait.untagged_count,
            ),
            (
                full.cluster.global_stats.total_sessions,
                full.cluster.global_stats.total_decisions,
                full.cluster.global_stats.total_bugfixes,
                full.cluster.global_stats.total_summaries,
                full.cluster.untagged_count,
            )
        );
        assert_eq!(
            portrait.global_stats.cognitive_levels,
            full.cluster.global_stats.cognitive_levels
        );
        assert_eq!(
            portrait.global_stats.collaboration_modes,
            full.cluster.global_stats.collaboration_modes
        );
        assert_eq!(
            portrait.global_stats.project_ranking,
            full.cluster.global_stats.project_ranking
        );
        for (item, project) in portrait.eligible_items.iter().zip(&portrait.item_projects) {
            assert!(items.iter().any(|original| std::ptr::eq(*item, original)));
            assert_eq!(full.cluster.item_projects[item.id().as_str()], *project);
        }
    }

    #[test]
    fn portrait_comparison_windows_share_collision_aware_project_identity() {
        let mut current_path = linked_observation("current-path");
        current_path
            .set_tags(vec![Tag::new("/root/a/work/mutil-om").unwrap()])
            .unwrap();
        let mut current_alias = linked_observation("current-alias");
        current_alias
            .set_tags(vec![Tag::new("om").unwrap()])
            .unwrap();
        let mut previous_path = linked_observation("previous-path");
        previous_path
            .set_tags(vec![Tag::new("/root/b/work/mutil-om").unwrap()])
            .unwrap();
        let current = vec![current_path, current_alias];
        let previous = vec![previous_path];
        let sources = HashMap::from([
            ("current-path".into(), "codex-session".into()),
            ("current-alias".into(), "codex-session".into()),
            ("previous-path".into(), "claude-code-session".into()),
        ]);

        let portrait = portrait_session_observation_windows(&[&current, &previous], &sources);
        let full = cluster_session_observation_windows(&[&current, &previous], &sources);

        assert_eq!(
            portrait[0].item_projects,
            vec!["path:/root/a/work/mutil-om", "other"]
        );
        assert_eq!(
            portrait[1].item_projects,
            vec!["path:/root/b/work/mutil-om"]
        );
        assert_eq!(
            portrait[0]
                .data_quality
                .ambiguous_project_alias_observations,
            1
        );
        for index in 0..2 {
            assert_eq!(
                portrait[index].data_quality,
                full[index].cluster.data_quality
            );
            assert_eq!(
                portrait[index].global_stats.project_ranking,
                full[index].cluster.global_stats.project_ranking
            );
        }
    }
}
