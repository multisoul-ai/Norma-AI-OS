use super::*;
use brain::knowledge_map::delivery::{acknowledge, request, review};

#[test]
fn rejected_snapshot_survives_and_only_explicit_rework_can_resume() {
    let mut map = ready(3);
    map.host_schedule = None;
    let ids = vec!["n0".to_string(), "n1".to_string()];
    for i in 0..3 {
        for n in &mut map.nodes[..3] {
            n.status = Status::Done;
            n.resolution_summary = Some(format!("done {i}"));
        }
        map.nodes[3].status = Status::Ready;
        let rev = map.revision;
        review(&mut map, rev, &ids, "shared failure").unwrap();
        map = serde_json::from_value(json!(map)).unwrap();
        assert_eq!(map.delivery.rounds.len(), (i + 1).min(2));
    }
    assert!(map.delivery.versions.is_empty());
    assert_eq!(map.delivery.defects, ids);
    let rev = map.revision;
    let snap = map.delivery.rejected.clone().unwrap();
    assert_eq!(snap.revision, rev);
    assert_eq!(snap.report, "shared failure");
    assert!(review(&mut map, rev, &[], "stale pass").is_err());
    assert!(request(&mut map, "other", "n2", "redo", true).is_err());
    request(&mut map, "one", "n0", "redo", true).unwrap();
    request(&mut map, "one", "n0", "redo", true).unwrap();
    assert_eq!(map.revision, rev + 1);
    assert_eq!(map.delivery.target.as_deref(), Some("n0"));
    assert_eq!(map.nodes[1..3], snap.nodes[1..3]);
    assert!(request(&mut map, "two", "n1", "redo", true).is_err());
    acknowledge(&mut map.delivery, "n0", "run");
    map.nodes[0].status = Status::Done;
    map.nodes[0].resolution_summary = Some("new proof".into());
    map.nodes[3].status = Status::Ready;
    let rev = map.revision;
    review(&mut map, rev, &ids, "still missing").unwrap();
    assert_eq!(map.delivery.rounds.len(), 2);
    assert_eq!(map.delivery.blocked.as_deref(), Some("still missing"));
    assert!(map.delivery.versions.is_empty());
}
