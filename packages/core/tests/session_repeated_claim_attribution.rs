use chrono::Utc;
use refine_core::knowledge::{assign_session_observation_ids, DocumentId};
use refine_core::session::{
    annotate_observations, facets_to_items, parse_facet_response, session_projection_evidence,
    MessageRole, SessionAttribution, SourceMessageReference,
};
use serde_json::json;
use std::collections::HashMap;

const SESSION_REF: &str = "remem://raw-session/v2/synthetic/local/project/session";

fn annotation(field: &str, first: MessageRole, second: MessageRole) -> String {
    let facets = parse_facet_response(
        &json!({
            "session_summary":"notes","cognitive_level":"competent","collaboration_mode":"review",
            (field):["keep cache","keep   cache"],
            "evidence":[
                {"field":field,"index":0,"message_ids":[10]},
                {"field":field,"index":1,"message_ids":[11]}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let sources = [
        SourceMessageReference {
            id: 10,
            role: first,
            event_time: Utc::now(),
        },
        SourceMessageReference {
            id: 11,
            role: second,
            event_time: Utc::now(),
        },
    ];
    let mut items = facets_to_items(&facets, &DocumentId::from("doc"), Some("demo"));
    assign_session_observation_ids(&mut items, SESSION_REF).unwrap();
    assert_eq!(items[1].id(), items[2].id());
    let evidence = session_projection_evidence(&facets, &sources, &items).unwrap();
    let labels = SessionAttribution::from_projection_evidence(&evidence).unwrap();
    // The projection repository retains only the first row for a stable id.
    let stored = &items[..2];
    let annotated = annotate_observations(stored, &HashMap::from([("doc".to_string(), labels)]));
    assert!(annotated[1].title().ends_with("keep cache"));
    annotated[1].title().to_owned()
}

#[test]
fn later_duplicate_does_not_turn_the_retained_user_decision_into_an_agent_claim() {
    let title = annotation("decisions", MessageRole::User, MessageRole::Assistant);
    assert!(title.contains("仅一条用户原话"), "{title}");
}
#[test]
fn later_duplicate_does_not_credit_the_user_for_an_agent_only_bugfix() {
    let title = annotation("bugs_fixed", MessageRole::Assistant, MessageRole::User);
    assert!(title.contains("仅 Agent 消息"), "{title}");
}
