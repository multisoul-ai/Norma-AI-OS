//! 推进图唯一 ACP Worker（Subagent）的初始/续跑提示词构造，以及 1 步极简图自动直启判定。

use super::staff::MAP_GRANULARITY;
use crate::staff::policy::risk_categories;
use norma::protocol::{
    KnowledgeMap, MapNodeCategory, NodeActor, NodeStatus, Wish, WorkspaceProjectSummary,
};
use serde_json::json;
use std::path::Path;

pub struct MapWorkerPromptInput<'a> {
    pub map: &'a KnowledgeMap,
    pub wish: Option<&'a Wish>,
    pub projects: &'a [WorkspaceProjectSummary],
    pub norma_bin: &'a Path,
    pub focus_node_id: Option<&'a str>,
    pub extra_instruction: Option<&'a str>,
    pub shared_repo_warning: bool,
}

/// D6 判定：是否为符合自主直启条件的「1 步极简推进图」。
/// 要求：除终点与已排除外恰有 1 个非迷雾、就绪的 `actor=ai` 节点，且标题/说明/目标均不命中高危词。
pub fn is_auto_start_eligible_simple_map(map: &KnowledgeMap) -> bool {
    let active_nodes: Vec<_> = map
        .nodes
        .iter()
        .filter(|n| n.status != NodeStatus::Excluded && n.category != MapNodeCategory::Destination)
        .collect();
    if active_nodes.len() != 1 {
        return false;
    }
    let sole = active_nodes[0];
    if sole.actor != NodeActor::Ai
        || sole.category == MapNodeCategory::Fog
        || sole.status != NodeStatus::Ready
    {
        return false;
    }
    let combined = format!(
        "{}\n{}\n{}\n{}",
        map.destination_summary, map.notes, sole.title, sole.question_or_goal
    );
    risk_categories(&combined).is_empty()
}

/// 构造推进图唯一 ACP Worker 首次启动或冷启续跑的完整任务提示词。
pub fn build_map_worker_initial_prompt(input: &MapWorkerPromptInput<'_>) -> String {
    let bin = format!(
        "'{}'",
        input.norma_bin.display().to_string().replace('\'', "'\\''")
    );
    let map = input.map;
    let guidance = crate::acp::worker_scope::WorkerScope::for_map(map).guidance();
    let wish_title = input
        .wish
        .map(|w| w.title.as_str())
        .unwrap_or(map.destination_summary.as_str());
    let projects_json = json!(input
        .projects
        .iter()
        .map(|p| json!({"area_id": p.area_id, "name": p.name, "root": p.root}))
        .collect::<Vec<_>>());
    let map_json = serde_json::to_string_pretty(&json!({
        "map_id": map.id,
        "wish_id": map.wish_id,
        "revision": map.revision,
        "destination_summary": map.destination_summary,
        "notes": map.notes,
        "nodes": map.nodes,
        "decisions_so_far": map.decisions_so_far,
    }))
    .unwrap_or_default();

    let mut focus_section = String::new();
    if let Some(node_id) = input.focus_node_id.filter(|s| !s.trim().is_empty()) {
        focus_section.push_str(&format!(
            "\n## 本轮重点聚焦节点\n请优先处理或重试节点 `{node_id}`，完成后继续推进后续就绪的 AI 节点。\n"
        ));
    }
    if let Some(extra) = input.extra_instruction.filter(|s| !s.trim().is_empty()) {
        focus_section.push_str(&format!("\n## 来自用户 / Super 的补充指令\n{extra}\n"));
    }
    let worktree_hint = if input.shared_repo_warning {
        "\n- **多图同仓提示**：当前工作空间有另一张推进图也在操作同一仓库；改动代码前请优先创建独立 `git worktree` 或做好分支隔离，避免相互覆盖。\n"
    } else {
        ""
    };

    format!(
        "你是本张推进图（`{map_id}`，目标「{wish_title}」）的**唯一专属 ACP Worker（Subagent）**。\n\
你负责自主连续推进整张推进图上所有可执行的前沿 `actor=ai` 节点，直到全部 AI 节点完成或触达需要用户拍板的 `actor=hitl` / `actor=me` / `destination` 关卡，然后停下向 Super（幕僚主 Agent）交卷汇报。\n\n\
## 并行 Subagent 与实时更新推进图规则\n\
1. **自主并行**：遇到多个互不阻塞的前沿 AI 节点或复杂调研/编码任务，可自行拉起你的 subagent 并行处理，并可同时将多个就绪 AI 节点标为 `running`。\n\
2. **主 Worker 统一写图**：为了避免多个 subagent 并发修改引发 `map.conflict_revision`，请由你作为主 Worker 汇总各 subagent 成果后统一调用下方 `norma` 命令更新推进图；若遇 `map.conflict_revision`，先调 `map get` 拿最新 `--rev` 重试。\n\
3. **节点推进规范**：\n\
   - 开始某（些）AI 节点前：`{bin} brain map set-node-status {map_id} --rev <rev> --node <node_id> --status running`\n\
   - 完成后立刻结案：`{bin} brain map set-node-status {map_id} --rev <rev> --node <node_id> --status done --summary '<1句结果与验证证据>' [--artifacts-json '[\"/path/a\"]']`\n\
   - 失败无法继续：`{bin} brain map set-node-status {map_id} --rev <rev> --node <node_id> --status failed --reason '<原因>'`\n\
   - {MAP_GRANULARITY}\n\
   - 仅在发现新成果、关键依赖或迷雾有了结论时修图。迷雾无需新增工作时，传 `nodes=[]`、`exit_node_ids=[]` 和 `resolution_summary` 结案。命令：`{bin} brain map patch {map_id} --rev <rev> --json '...'` 或 `{bin} brain map expand-fog {map_id} --rev <rev> --fog <fog_id> --json '...'`\n\
   - 读取最新图与 rev：`{bin} brain map get {map_id}`\n\
4. **权限、自主推进与红线**：\n{guidance}\n工具权限由宿主处理，直接发起任务所需的工具调用，不要另行询问。仅在确需本人登录、实物操作、用户独占信息或决定时才用原生提问，问题以「需要人工」开头。普通技术选择自行处理，先做所有不依赖阻塞项的工作。\n\
   - 本推进图已获派出授权：关联项目目录内的常规检索、读写编辑、构建、测试及连续可执行 `actor=ai` 步骤必须自主一做到底，**不得逐项请示或中途反复询问确认**。{worktree_hint}\
   - 遇到授权内可自行安全恢复的问题（如编译错误、单测失败、命令参数调整、`map.conflict_revision` 等），先在本地排查修复并重跑验证，不要中断打扰用户。\n\
   - 仅在真正无法继续时（如关键需求歧义无法安全假设、工具被拒绝且无其他可行路径、环境硬阻塞）才停下一次性集中说明阻碍、已尝试方案与所需授权/决策；常规实现细节不发起原生提问。\n\
   - 严格遵守用户的目标与限制，工具获准不代表可以扩大任务范围。严禁绕过或代替用户批准高危动作；严禁尝试修改/完成 `actor=hitl`、`actor=me` 或 `category=destination` 节点，严禁操作其他推进图。\n\
5. **交卷汇报**：在停下前务必核对已完成的 AI 节点都已标为 `done`，成果统一交由用户验收；并在最终回复中用简洁中文列出：① 已完成节点与关键产物/测试证据，② 接下来待用户拍板或验收的关卡，③ 若有失败或阻塞说明具体原因。\n\n\
## 本推进图关联项目目录\n{projects_json}\n{focus_section}\n## 当前推进图完整快照\n```json\n{map_json}\n```",
        map_id = map.id,
    )
}

/// 向保活中的同一 ACP MapWorker 会话发送增量续跑/补充指令。
pub fn build_map_worker_followup_prompt(
    map: &KnowledgeMap,
    text: &str,
    focus_node_id: Option<&str>,
) -> String {
    let focus = focus_node_id
        .filter(|s| !s.trim().is_empty())
        .map(|id| format!("请重点聚焦节点 `{id}`。"))
        .unwrap_or_default();
    format!(
        "【续跑/补充指令】（推进图 `{}` 当前最新 rev={}）{focus}\n{}\n\n{MAP_GRANULARITY}\n请先核对最新 rev（如有需要可调 `norma brain map get {}`），在授权范围内自主连续推进所有就绪 AI 节点并自行安全处理可恢复问题，不逐项请示。工具权限由宿主处理，不另行询问。仅在真正受阻或到达人工关卡/全部完成后集中交卷。",
        map.id, map.revision, text, map.id
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::knowledge_map::{create_map, WorkspaceAreaCatalog};
    use norma::protocol::{ChartMapPayload, MapNodeInput};

    fn make_simple_map(node_title: &str, actor: NodeActor, cat: MapNodeCategory) -> KnowledgeMap {
        let catalog = WorkspaceAreaCatalog::from_pairs([("a1", "Alpha")]);
        create_map(
            "m-simple",
            "w-simple",
            ChartMapPayload {
                destination_summary: "完成小任务".into(),
                notes: String::new(),
                area_id: Some("a1".into()),
                nodes: vec![
                    MapNodeInput {
                        id: "n1".into(),
                        title: node_title.into(),
                        question_or_goal: "执行并验证".into(),
                        category: cat,
                        actor,
                        area_id: Some("a1".into()),
                        blocked_by: vec![],
                    },
                    MapNodeInput {
                        id: "dest".into(),
                        title: "验收".into(),
                        question_or_goal: "确认结果".into(),
                        category: MapNodeCategory::Destination,
                        actor: NodeActor::Hitl,
                        area_id: Some("a1".into()),
                        blocked_by: vec!["n1".into()],
                    },
                ],
            },
            &catalog,
            100,
            None,
        )
        .expect("建图成功")
        .0
    }

    /// 场景：验证 1 步极简图直启判定与 Worker 初始提示词核心约束。
    /// 数据构造：安全 1 步 AI 图、高危 1 步图、含迷雾 1 步图。
    /// 执行过程：分别调用 `is_auto_start_eligible_simple_map` 与 `build_map_worker_initial_prompt`。
    /// 安全图允许直启，高危与迷雾图不直启。首轮和续跑都要把工序留在执行流，防止修图时拆碎成果。
    #[test]
    fn simple_map_auto_start_and_worker_prompt_rules() {
        let safe = make_simple_map("修复文案拼写", NodeActor::Ai, MapNodeCategory::Execution);
        assert!(
            is_auto_start_eligible_simple_map(&safe),
            "无高危词的 1 步 AI 极简图应符合自动直启条件"
        );
        let risky = make_simple_map(
            "执行 git push 发布上线",
            NodeActor::Ai,
            MapNodeCategory::Execution,
        );
        assert!(
            !is_auto_start_eligible_simple_map(&risky),
            "命中高危词的 1 步图绝不得自动直启"
        );
        let foggy = make_simple_map("调研未知区域", NodeActor::Ai, MapNodeCategory::Fog);
        assert!(
            !is_auto_start_eligible_simple_map(&foggy),
            "含迷雾节点的图不得自动直启"
        );

        let mut dispatched = safe.clone();
        dispatched.execution_approved = true;
        dispatched.destination_summary = "Add preview panel".into();
        dispatched.worker_config = Some(norma::protocol::MapWorkerConfig {
            grant: Some(norma::protocol::MapWorkerGrant {
                confirmed_goal: dispatched.destination_summary.clone(),
                restricted: Some(false),
                repository: None,
                project_roots: vec![],
                confirmed_at_ms: 1,
            }),
            ..Default::default()
        });
        let prompt = build_map_worker_initial_prompt(&MapWorkerPromptInput {
            map: &dispatched,
            wish: None,
            projects: &[WorkspaceProjectSummary {
                area_id: "a1".into(),
                name: "Alpha".into(),
                root: "/tmp/alpha".into(),
                loaded: true,
                active_workers: 0,
                pending_questions: 0,
            }],
            norma_bin: Path::new("/bin/norma"),
            focus_node_id: Some("n1"),
            extra_instruction: Some("优先跑单测"),
            shared_repo_warning: true,
        });
        assert!(
            !prompt.contains("禁止修改项目"),
            "preview 不应误触发只读提示"
        );
        for required in [
            "唯一专属 ACP Worker",
            "--status running",
            "git worktree",
            "优先跑单测",
            "`n1`",
            "/tmp/alpha",
            "不得逐项请示",
            "可自行安全恢复",
            "真正无法继续",
            "统一交由用户验收",
            "严禁绕过或代替用户批准高危动作",
        ] {
            assert!(
                prompt.contains(required),
                "Worker 提示词必须包含 {required}"
            );
        }
        let followup = build_map_worker_followup_prompt(&safe, "继续推进", Some("n1"));
        for turn in [&prompt, &followup] {
            assert!(
                turn.contains("独立验收") && turn.contains("执行流"),
                "初始与续跑都要区分独立成果和执行细节"
            );
            assert!(
                turn.contains("工具权限由宿主处理"),
                "工具申请不得重复向用户确认"
            );
            assert!(!turn.contains("需要新增/调整步骤"), "不能按执行步骤扩图");
        }
        for required in ["rev=", "自主连续推进", "可恢复问题", "不逐项请示", "`n1`"]
        {
            assert!(
                followup.contains(required),
                "Worker 续跑提示词必须包含 {required}"
            );
        }
    }
}
