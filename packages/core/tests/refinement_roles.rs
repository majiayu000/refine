use refine_core::refinement::{Conversation, Role};

#[test]
fn user_assistant_turns_keep_the_question_and_last_answer() {
    let text = "User: question\nAssistant: one\nUser: next\nAI: two";
    let parsed = Conversation::parse(text).unwrap();
    assert_eq!(parsed.raw, text);
    assert_eq!(parsed.get_question(), Some("question"));
    assert_eq!(parsed.get_answer(), Some("two"));
    assert_eq!(parsed.messages.len(), 4);
    assert_eq!(parsed.messages[2].role, Role::Human);
    assert_eq!(parsed.messages[2].content, "next");
}

#[test]
fn aliases_do_not_rewrite_message_bodies() {
    let parsed = Conversation::parse(
        "User: cite OpenAI: first\r\n AI: keep User: in this answer\r\n  OpenAI: unchanged",
    )
    .unwrap();
    assert_eq!(parsed.get_question(), Some("cite OpenAI: first"));
    assert_eq!(
        parsed.get_answer(),
        Some("keep User: in this answer\n  OpenAI: unchanged")
    );
    for pair in ["Q: ask\nA: answer", "Human: ask\nAssistant: answer"] {
        let c = Conversation::parse(pair).unwrap();
        assert_eq!(c.get_question(), Some("ask"));
        assert_eq!(c.get_answer(), Some("answer"));
    }
    let plain = Conversation::parse("A reference to User: in prose").unwrap();
    assert_eq!(plain.get_question(), Some("A reference to User: in prose"));
}
