use refine_core::knowledge::Document;

#[test]
fn capture_identity_is_unique_without_an_explicit_url() {
    let one = Document::new("notes", "first");
    let two = Document::new("notes", "second");
    assert_ne!(one.url(), two.url());
    assert_eq!(one.url(), format!("refine://notes/{}", one.id()));
    assert_eq!(one.clone().url(), one.url());
}

#[test]
fn blank_input_cannot_erase_the_identity_but_an_explicit_url_can_replace_it() {
    let mut doc = Document::new("notes", "original");
    let fallback = doc.url().to_string();
    doc.set_url("\t　");
    assert_eq!(doc.url(), fallback);
    doc.set_url("fixture://named/123");
    assert_eq!(doc.url(), "fixture://named/123");
    doc.set_url("");
    assert_eq!(doc.url(), "fixture://named/123");
}
