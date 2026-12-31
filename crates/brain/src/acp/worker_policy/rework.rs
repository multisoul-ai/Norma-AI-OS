//! A narrower version must never reuse the ordinary worker's blanket write authority.
use super::*;
use norma::protocol::KnowledgeMap;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Rework {
    map: String,
    target: String,
    own: Vec<PathBuf>,
    siblings: Vec<PathBuf>,
}

impl Rework {
    pub(crate) fn for_map(map: &KnowledgeMap) -> Option<Self> {
        let target = map.delivery.target.clone()?;
        let mut result = Self {
            map: map.id.clone(),
            target,
            own: vec![],
            siblings: vec![],
        };
        if let Some(version) = map.delivery.rework_baseline() {
            for n in &version.nodes {
                let paths = if n.id == result.target {
                    &mut result.own
                } else {
                    &mut result.siblings
                };
                paths.extend(n.artifact_refs.iter().map(PathBuf::from));
            }
        }
        Some(result)
    }

    fn writable(&self, root: &Path, candidate: &Path) -> bool {
        let Ok(path) = candidate.canonicalize() else {
            return false;
        };
        if path != candidate || !path.starts_with(root) || !path.is_file() {
            return false;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if !path.metadata().is_ok_and(|m| m.nlink() == 1) {
                return false;
            }
        }
        self.own.iter().any(|p| root.join(p) == path)
            && !self.siblings.iter().any(|p| root.join(p) == path)
    }

    fn status_command(&self, raw: &Value, bin: &Path) -> bool {
        let Ok(commands) = extract_commands(raw) else {
            return false;
        };
        let [cmd] = commands.as_slice() else {
            return false;
        };
        let Some(args) = plain_arguments(cmd, 0) else {
            return false;
        };
        let [program, brain, map, action, id, rest @ ..] = args.as_slice() else {
            return false;
        };
        Path::new(program) == bin
            && brain == "brain"
            && map == "map"
            && id == &self.map
            && ((action == "get" && rest.is_empty())
                || (action == "set-node-status"
                    && rest
                        .windows(2)
                        .any(|pair| pair[0] == "--node" && pair[1] == self.target)))
    }
}

impl WorkerPermissionPolicy {
    pub(crate) fn permits_rework_request(
        &self,
        tool: &str,
        kind: &str,
        raw: &Value,
        locations: &Value,
        cwd: &Path,
    ) -> bool {
        let Some(scope) = &self.scope.rework else {
            return true;
        };
        let tool = tool.to_ascii_lowercase();
        if is_shell_tool(&tool) || kind == "execute" {
            return scope.status_command(raw, &self.norma_bin);
        }
        if has_command_smuggling(raw) || is_subagent_tool(&tool) || kind == "delete" {
            return false;
        }
        if is_read_tool(&tool) && matches!(kind, "" | "read" | "search") {
            return true;
        }
        let [root] = self.project_roots.as_slice() else {
            return false;
        };
        let Some(dir) = extract_workdir(raw, cwd) else {
            return false;
        };
        let paths = extract_paths(raw, locations);
        is_write_tool(&tool)
            && matches!(kind, "" | "edit")
            && !paths.is_empty()
            && paths.iter().all(|p| scope.writable(root, &dir.join(p)))
    }
}

#[test]
fn rework_only_updates_an_exclusive_artifact_or_its_own_status() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    for p in ["mine", "other", "shared"] {
        std::fs::write(root.join(p), "old").unwrap();
    }
    let policy = WorkerPermissionPolicy {
        scope: WorkerScope::default(),
        norma_bin: "/bin/norma".into(),
        project_roots: vec![root.clone()],
        brain_state_root: None,
    };
    let mut policy = policy;
    policy.scope.rework = Some(Rework {
        map: "m".into(),
        target: "t".into(),
        own: vec!["mine".into(), "shared".into()],
        siblings: vec!["other".into(), "shared".into()],
    });
    let ok = |name, kind, raw: Value| {
        policy.permits_rework_request(name, kind, &raw, &Value::Null, &root)
    };
    use serde_json::json;
    assert!(ok("Edit", "edit", json!({"path":"mine"})));
    for path in ["shared", "other", "../other", "missing"] {
        assert!(!ok("Edit", "edit", json!({"path":path})));
    }
    assert!(!ok("Write", "edit", json!({"paths":["mine","other"]})));
    assert!(!ok("Agent", "other", json!({})));
    assert!(!ok("Bash", "execute", json!({"command":"cp mine other"})));
    assert!(ok(
        "Bash",
        "execute",
        json!({"command":"/bin/norma brain map set-node-status m --node t --status done"})
    ));
    assert!(!ok(
        "Bash",
        "execute",
        json!({"command":"/bin/norma brain map set-node-status m --node s --status done"})
    ));
}
