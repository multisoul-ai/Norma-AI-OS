use norma::protocol::MessageIntent;

/// 场景：验证 `MessageIntent::InvokeSkill` 在有无 `wish_id` 时的序列化兼容性与 `wish_id()` 返回值。
/// 数据构造：不含 `wish_id` 的旧式 JSON 与带 `wish_id` 的完整变体，以及 `ChartMap`。
/// 预期结果：`InvokeSkill` 正确往返序列化并按需返回 `Option<&str>`。
#[test]
fn message_intent_invoke_skill_roundtrips_with_optional_wish_id() {
    let plain = MessageIntent::InvokeSkill {
        skill_name: "demo-polish".into(),
        skill_path: "/tmp/demo-polish/SKILL.md".into(),
        wish_id: None,
    };
    assert_eq!(plain.wish_id(), None, "未关联愿望时 wish_id 应为 None");
    let encoded = serde_json::to_string(&plain).expect("serialize");
    assert!(!encoded.contains("wish_id"), "wish_id 为 None 时应省略字段");
    let decoded: MessageIntent = serde_json::from_str(&encoded).expect("deserialize");
    assert_eq!(decoded, plain);

    let with_wish = MessageIntent::InvokeSkill {
        skill_name: "demo-polish".into(),
        skill_path: "/tmp/demo-polish/SKILL.md".into(),
        wish_id: Some("w-1".into()),
    };
    assert_eq!(with_wish.wish_id(), Some("w-1"));
    let chart = MessageIntent::ChartMap {
        wish_id: "w-2".into(),
    };
    assert_eq!(chart.wish_id(), Some("w-2"));
}
