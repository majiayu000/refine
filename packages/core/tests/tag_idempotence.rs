use refine_core::error::DomainError;
use refine_core::knowledge::{Item, Tag};

fn full() -> Item {
    let mut item = Item::new_knowledge("title", "body");
    for i in 0..20 {
        item.add_tag(Tag::new(&format!("tag-{i}")).unwrap())
            .unwrap();
    }
    item
}
#[test]
fn reapplying_a_normalized_tag_at_capacity_is_a_no_op() {
    let mut item = full();
    let before = serde_json::to_value(&item).unwrap();
    item.add_tag(Tag::new("  TAG-19  ").unwrap()).unwrap();
    assert_eq!(serde_json::to_value(item).unwrap(), before);
}
#[test]
fn a_new_tag_still_exceeds_the_limit_without_mutation() {
    let mut item = full();
    let before = item.tags().to_vec();
    assert!(matches!(
        item.add_tag(Tag::new("extra").unwrap()),
        Err(DomainError::TooManyTags)
    ));
    assert_eq!(item.tags(), before);
}
