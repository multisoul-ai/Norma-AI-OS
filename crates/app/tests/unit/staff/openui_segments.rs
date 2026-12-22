use super::*;

const OK: &str =
    r#"{"kind":"report","title":"Smoke","rows":[{"label":"A","detail":"ok","status":"passed"}]}"#;

// Two reports surrounding ordinary Markdown keep their order. A fenced example stays code.
#[test]
fn openui_interleaves_only_top_level_blocks() {
    let input = format!("**A**\n```openui\n{OK}\n```\nB\n~~~openui\n{OK}\n~~~\nC");
    let parts = split(&input, false);
    assert!(
        matches!(&parts[..], [Part::Markdown(a), Part::View(_), Part::Markdown(b), Part::View(_), Part::Markdown(c)]
        if a.trim()=="**A**" && b.trim()=="B" && c.trim()=="C"),
        "preserve all five segments: {parts:?}"
    );
    let example = format!("````md\n```openui\n{OK}\n```\n````");
    assert!(
        matches!(&split(&example, false)[..], [Part::Markdown(s)] if *s == example),
        "no nested activation"
    );
}

// A syntactically valid JSON value without a closing fence cannot be opened, even on replay.
#[test]
fn openui_stream_waits_for_real_closure() {
    let input = format!("```openui\r\n{OK}\r\n");
    assert!(
        matches!(split(&input, true).as_slice(), [Part::Waiting]),
        "wait for the fence"
    );
    assert!(
        matches!(split(&input, false).as_slice(), [Part::Fallback(_)]),
        "stopped stream remains text"
    );
    assert!(
        matches!(split(&(input + "```"), false).as_slice(), [Part::View(_)]),
        "CRLF closes cleanly"
    );
}

// Unknown views, active properties, forged workspace, invalid status and excess bytes all fail closed.
#[test]
fn openui_rejects_untrusted_data() {
    for body in [
        OK.replace("report", "button"),
        OK.replace("passed", "run"),
        OK.replace("ok", &"x".repeat(601)),
        OK.replace("Smoke", &"x".repeat(97)),
        OK.replace("\"rows\"", "\"action\":\"exec\",\"rows\""),
        OK.replace("\"title\"", "\"workspace\":\"other\",\"title\""),
        format!("{OK}{}", " ".repeat(MAX_BYTES)),
        "{broken".into(),
    ] {
        let source = format!("```openui\n{body}\n```");
        assert!(
            matches!(&split(&source, false)[..], [Part::Fallback(_)]),
            "unsafe block became interactive"
        );
    }
}

// Each of three kinds has exactly three distinct statuses. Try all 27 combinations:
// nine valid pairs and eighteen cross-kind mismatches. Round-trip only the accepted pairs.
#[test]
fn openui_kinds_use_disjoint_status_sets() {
    let groups = [
        ("report", ["passed", "failed", "uncovered"]),
        ("comparison", ["preferred", "alternative", "deferred"]),
        ("progress", ["done", "active", "pending"]),
    ];
    for (kind, accepted) in groups {
        for (_, group) in groups {
            for status in group {
                let json = OK.replace("report", kind).replace("passed", status);
                let view = View::parse(&json);
                assert_eq!(
                    view.is_some(),
                    accepted.contains(&status),
                    "kind={kind} status={status}"
                );
                if let Some(view) = view {
                    assert_eq!(
                        serde_json::to_string(&view).unwrap(),
                        json,
                        "typed data retains exact values"
                    );
                }
            }
        }
    }
}

// Serde can deserialize structs from arrays and unit enums from tagged objects. The wire
// format only permits named fields and string statuses. Duplicate fields are invalid too.
#[test]
fn openui_requires_named_objects_and_string_enums() {
    for json in [
        r#"["report","Smoke",[]]"#,
        r#"{"kind":"report","title":"Smoke","rows":[["A","ok","passed"]]}"#,
        r#"{"kind":{"report":null},"title":"Smoke","rows":[]}"#,
        r#"{"kind":"report","title":"Smoke","rows":[{"label":"A","detail":"ok","status":{"passed":null}}]}"#,
        r#"{"kind":"comparison","kind":"report","title":"Smoke","rows":[]}"#,
    ] {
        assert!(View::parse(json).is_none(), "noncanonical data: {json}");
    }
}

// The ninth fence cannot open a panel. A fallback preview is bounded, so the following
// Markdown must remain a separate segment even if that fence exceeds the preview limit.
#[test]
fn openui_overflow_keeps_following_markdown() {
    let mut source = format!("```openui\n{OK}\n```\n").repeat(MAX_BLOCKS);
    source.push_str(&format!(
        "```openui\n{OK}{}\n```\n**Next**",
        " ".repeat(1024)
    ));
    let parts = split(&source, false);
    assert_eq!(
        parts.iter().filter(|p| matches!(p, Part::View(_))).count(),
        MAX_BLOCKS,
        "panel cap"
    );
    assert!(
        matches!(&parts[MAX_BLOCKS..], [Part::Fallback(_), Part::Markdown(t)] if t.trim() == "**Next**"),
        "keep text after excess fence"
    );
}

// CommonMark treats a four-space indent or a tab as code, not a closing marker.
#[test]
fn openui_unclosed_indented_fences_stay_plain() {
    for prefix in ["    ", "\t"] {
        let input = format!("```openui\n{OK}\n{prefix}```");
        assert!(
            matches!(&split(&input, false)[..], [Part::Fallback(_)]),
            "not a closing fence with prefix {prefix:?}"
        );
    }
}

// The first stored answer can be seq 2 while the next streamed answer is round 2.
// Their first text blocks must not share a GPUI text state or expansion key.
#[test]
fn openui_stream_and_history_never_share_keys() {
    let saved = message_key(1, Some(2), 1, 0);
    assert_ne!(
        saved,
        message_key(1, None, 2, 0),
        "the live answer has its own key"
    );
    assert_ne!(
        saved,
        message_key(2, Some(2), 1, 0),
        "workspace reset invalidates old keys"
    );
    assert_eq!(
        saved,
        message_key(1, Some(2), 1, 0),
        "stored keys are stable"
    );
}
