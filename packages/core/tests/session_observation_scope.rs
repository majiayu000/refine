use refine_core::knowledge::{DocumentId, Item, ItemType};
use refine_core::session::{
    cluster_session_observation_windows, cluster_session_observations,
    portrait_session_observations,
};
use std::collections::HashMap;

fn linked(mut item: Item, key: &str) -> Item {
    item.set_document_id(DocumentId::from(key));
    item
}

#[test]
fn non_observations_neither_degrade_nor_enter_the_session_cohort() {
    let items = vec![
        linked(Item::new_observation("session", "ok"), "known"),
        linked(Item::new_knowledge("article", "external"), "external"),
        linked(Item::new_skill("build", "tool"), "known"),
        Item::new_snippet("example", "no document"),
    ];
    let sources = HashMap::from([
        ("known".to_string(), "codex-session".to_string()),
        ("external".to_string(), "article".to_string()),
    ]);
    let cluster = cluster_session_observations(&items, &sources);
    let comparison = portrait_session_observations(&items, &sources);
    let quality = &cluster.cluster.data_quality;
    assert_eq!(quality.input_observations, 1);
    assert_eq!(quality.source_excluded_observations, 0);
    assert_eq!(quality, &comparison.data_quality);
    assert!(!quality.is_degraded());
    assert_eq!(cluster.cohort_items.len(), 1);
    assert_eq!(cluster.cohort_items[0].item_type(), ItemType::Observation);
    let windows = cluster_session_observation_windows(&[&items, &items[1..]], &sources);
    assert_eq!(&windows[0].cluster.data_quality, quality);
    assert_eq!(windows[1].cluster.data_quality.input_observations, 0);
    assert!(windows[1].cohort_items.is_empty());
}

#[test]
fn unsupported_and_detached_observations_still_have_their_own_buckets() {
    let items = vec![
        linked(Item::new_observation("other", "external"), "external"),
        Item::new_observation("orphan", "missing"),
    ];
    let result = cluster_session_observations(&items, &HashMap::new());
    let quality = result.cluster.data_quality;
    assert_eq!(quality.input_observations, 2);
    assert_eq!(quality.detached_observations, 1);
    assert_eq!(quality.source_excluded_observations, 1);
    assert_eq!(quality.eligible_observations, 0);
}
