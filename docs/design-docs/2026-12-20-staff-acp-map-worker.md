# Norma 幕僚推进图一图一 ACP Worker 架构设计

- **状态**：已定稿（2026-12-20 需求对齐 + 源码交叉 Review 闭环，零未决阻塞项）
- **视觉对比页**：[2026-12-20-staff-acp-map-worker.html](2026-12-20-staff-acp-map-worker.html)（Supervisor + Worker 调用链与结果前后对比）
- **关联文档**：[2026-12-19 幕僚模块重构执行规格](../exec-plans/2026-12-19-staff-knowledge-map.md)、[ADR-0029](../adr/0029-bind-brain-roles-by-token-and-authorize-staff-commands-in-host.md)、[ADR-0031](../adr/0031-workspace-staff-single-session-and-knowledge-map.md)、[ADR-0032](../adr/0032-staff-workspace-sandbox-and-authorization.md)
- **适用范围**：工作空间常驻幕僚主链路（旧单项目幕僚 `crates/app/src/app/brain_host/staff/dispatch.rs` 暂保持兼容，后续单独清理）

## 1. 背景与痛点

当前幕僚推进图（`KnowledgeMap`）存在两个结构性不稳定来源：

1. **按节点拆派多 Worker**：`dispatch_id` 与 `card_ref` 挂在单个 `MapNode` 上。前沿有多个就绪节点时，幕僚连续调用 `task assign` 拉起多张独立卡片，容易在同仓库下互相干扰或批量失败；每完成一个节点就必须唤醒幕僚验收并再次派发，往返冗长。
2. **画布 PTY 卡片投递脆弱**：`crates/app/src/app/brain_host/workspace_dispatch.rs` 通过创建画布 Native Agent Terminal 卡片、拉起 PTY、向终端模拟键入 prompt，再依赖 15 秒投递确认时钟（`WorkerPhase::Typed` → `Running` / `Unconfirmed`）与 hook 回调判断结束。任意终端启动慢、输入焦点干扰或 hook 丢失都会导致节点误标红。

与此同时，`crates/brain/src/acp/` 已具备成熟的 ACP 协议底座（支持 `ClaudeCode`、`Codex`、`Antigravity` 等后端的模型/思考强度探测、流式 `TraceItem`、`elicitation/create` 原生提问与 `session/cancel`）。

## 2. 目标范式：主 Agent（Super）↔ 托管 Subagent（MapWorker）

核心转变：**一张推进图（一件事 / 一个 Wish）只绑定 1 个专属 ACP Worker**。Super（幕僚）与 MapWorker 的关系直接对齐 **主 Agent（Parent）↔ Subagent（Child）**：
- **Super（主 Agent）**：统筹工作空间，与用户对话、建图（含 1 步极简图）、派发或通过命令向 Worker 转达消息/打断方向，并在 Worker 每次停下交卷时醒来统一验收、补齐漏标状态并向用户简洁汇报。
- **MapWorker（唯一 Subagent）**：接管整张推进图，连续推进全部就绪 AI 节点，内部自行按需启动自身 subagent 并行调研/编码，并持隔离 `MapWorker` Token 直接演进推进图；仅在触达人工关卡（`hitl`/`me`/`destination`）、失败或任务完成时停下回报 Super。

```text
用户 ⇄ Super（幕僚主 Agent：工作空间常驻 ACP 会话）
            │  ▲
            │  │ ① 建图（含 1 步极简图）+ 启动 / 发信 / 打断 MapWorker
            │  │ ② Worker 回合结束（到达 HITL / 完成 / 失败 / 漏标）自动回报唤醒 Super 验收汇总
            ▼  │
     推进图 KnowledgeMap（1 Wish ↔ 1 Map ↔ 1 ACP MapWorker）
            │  ▲
            │  │ 作用域隔离 Token（BrainRole::MapWorker，仅限本 map_id）
            │  │ norma brain map get / set-node-status(含 running) / patch / expand-fog
            ▼  │
     唯一专属 ACP Worker（MapWorkerManager 托管：Claude Code / Codex / Antigravity）
       ├─ 按需自启 Subagent 并行调研/编码，主 Worker 汇总后统一写图
       ├─ 本图关联多项目目录内：读写与常规构建/测试自动放行
       ├─ 目录外读写 / 高危命令 / 原生提问 → 转发幕僚聊天流，真实 JSON-RPC 回传结果
       └─ 独立落盘 maps/<map_id>.worker.json + .trace.jsonl（零污染 map.revision）
```

## 3. 已定夺的 14 项架构与产品决策

| # | 决策主题 | 定夺结论 |
|---|---|---|
| D1 | 推进图写权限 | Worker 拥有**本张推进图的完整写权限**（`set-node-status` 含并发 `running`、`patch` 修图、`expand-fog` 拨开迷雾）；严禁越权改 `Me` / `Hitl` / `Destination` / `Excluded` 或写其他 `map_id` |
| D2 | 可视化与介入形态 | **彻底不再创建画布 PTY 卡片**；在推进图顶部与全局雷达内嵌唯一 Worker 状态条与可展开实时 ACP 执行流（工具调用/思考/输出），支持发补充指令、暂停、继续与换引擎重派 |
| D3 | 一期引擎范围（交叉 Review 修订） | 一期仅开放风控完全可控的 **3 个已安装 ACP 引擎**（`Claude Code`、`Codex`、`Antigravity`），联动选择真实模型与思考强度；`OpenCode 2.x` 待补齐强拦截后再开放；非 ACP 引擎不出现在幕僚派发中 |
| D4 | 权限风控与提问回传 | 本推进图关联的**多项目目录内**读写与常规命令自动放行；目录外读写、高危破坏性命令及 Worker 原生提问转发到幕僚聊天流，由工作空间级 `PermissionHost` / `WorkspaceQuestionHost` 将真实结果回传给挂起的 ACP 请求 |
| D5 | 派发与节点入口收敛 | 派发入口统一收口到推进图级（决策卡 + 顶部 Worker 状态栏）；单节点详情移除旧 `NodeDispatchConfirm` 弹窗与「查看画布」，改为「让当前 Worker 聚焦 / 重试此节点」 |
| D6 | 1 步小事与自主开关 | 统一走推进图：1 步小事建「1 执行节点 + 终点」极简图，消灭无图裸派分叉。遵循 `staff_auto_dispatch`：自主开关开启且已有默认 ACP 引擎时，无 HITL/迷雾/高危的 1 步极简图直接自动拉起 Worker；复杂多步图或关闭开关时先推决策卡确认 |
| D7 | 跨多项目愿望 | 将本推进图及节点关联的全部项目根目录加入该 ACP Worker 的可写白名单（`cwd` 取首个关联项目，提示词提供各项目绝对路径），保持 1 图 1 Worker |
| D8 | 进程保活与续跑 | **按需保活 + 断点冷启续跑**：推进中与 HITL 暂停期保活（闲置 10 分钟、换引擎或 App 退出优雅释放）；续推时进程在则续发 `session/prompt`，已退出则携带最新 `KnowledgeMap` + `decisions_so_far` 冷启续跑 |
| D9 | 多图并行与改造范围 | 同一工作空间下**不同推进图可各自并行跑 1 个 ACP Worker**（多图指向同仓库时提示按需用 `git worktree` 隔离）；本次聚焦工作空间常驻幕僚主链路，旧单项目卡片派发后续单独清理 |
| D10 | 中途插话与打断（Subagent 语义） | 执行流「补充指令」默认进入待收信箱排队，等当前轮自然收尾立即续发（旁附「立即打断并发送」）；单节点「聚焦/重试」显式发 `session/cancel` 中断当前轮并保活续跑；同时支持直接对 Super 说话，由 Super 调工具向 Worker 发信或打断 |
| D11 | Worker 结束回报 Super | **完全对齐 Subagent 回报**：无论 Worker 停在到达 HITL/终点（正常）、报错失败还是漏标节点 `done`，回合结束时均自动把结构化交卷回执发回并唤醒 Super，由 Super 统一验收、补齐漏标状态并向用户简洁汇报 |
| D12 | 后台持续运行 | 切换桌面工作空间或开启手机服务关闭窗口后，运行中的 ACP MapWorker 继续在后台按自身 `desktop_workspace_id` 推进并落盘，切回工作空间即实时续看 |
| D13 | 运行态与轨迹独立持久化 | 高频运行态写入 `maps/<map_id>.worker.json`，轻量执行轨迹追加写入 `maps/<map_id>.trace.jsonl`（限长保留供重启回看）；**绝不写入 `maps/<map_id>.json` 或推进 `KnowledgeMap.revision`** |
| D14 | 启动崩溃自愈 | App 启动加载推进图时，自动将无活跃进程认领的孤儿 `Running` 节点自愈为 `Ready`（并结算残留运行态为中断），彻底避免 `protects_wish_from_deletion` 锁死愿望无法删除 |

## 4. 源码交叉 Review 发现的 4 项工程硬伤与根因修复

1. **Antigravity 权限隔离配置会封死 Worker 写代码（`crates/brain/src/acp/antigravity_config.rs:42-67`）**
   - 现状：`norma-staff` 硬写 `deny: ["write_file(*)", ...]` 且 `allowNonWorkspaceAccess: false`；`norma-brain` 未将 `write_file(*)` 纳入 `ask`。
   - 修复：新增独立 `--cli_dir_name norma-worker` 配置，设置 `toolPermission: "request-review"`、`allowNonWorkspaceAccess: true`、`ask: ["command(*)", "write_file(*)", "read_file(*)"]`、`deny: ["mcp(*)"]`，全部交由统一 `WorkerPermissionPolicy` + `PermissionHost` 裁决。
2. **旧 `QuestionHost` 绑死单任务 `TaskStore` 且直接返回 `decline`（`crates/brain/src/acp/questions.rs:16-107`）**
   - 现状：收到用户回答后向 ACP 返回 `{"action":"decline"}`，导致长跑 ACP Worker 拿不到答案。
   - 修复：新增工作空间级 `WorkspaceQuestionHost` 与对称 `PermissionHost`（均支持标明 `map_id` 避免多图并行提问/审批混淆），将用户回答真实回填为 `{"action":"accept","content":{...}}`、审批结果回填对应 `optionId`，让挂起的 ACP Worker 在本轮原地继续。
3. **用户写图缺工作空间锁 & `worker_run` 污染 `revision`（`crates/brain/src/session_store/maps.rs:216-248`）**
   - 现状：`user_complete_map_node` / `user_exclude_map_node` / `user_restore_map_node` 未加 `lock_workspace`，与 Worker 并发写图会丢更新；且运行态合入 `maps/<map_id>.json` 会引发 `map.conflict_revision`。
   - 修复：所有 `user_*_map_node` 统一加 `lock_workspace`；`KnowledgeMap` JSON 仅保留静态 `worker_config`，高频 `worker_run` 独立存 `maps/<map_id>.worker.json`（不改 `revision`）。
4. **独占 `AcpSession::abort()` 直接 `kill()` & 端点强绑前台 `active_workspace_id`（`client.rs:433-442`、`endpoint/workspace_staff.rs:47-120`）**
   - 现状：独占连接取消即杀子进程，无法实现「打断当前轮但保活会话」；后台工作空间 Worker 调 `norma brain map` 会被 `active_workspace_id` 校验拒绝。
   - 修复：`AcpSession` 区分 `cancel_turn()`（发 `session/cancel` + `drain_stale()`，仅排不干时退回 `kill()`）与 `terminate()`；Worker 进程注入 `NORMA_BRAIN_TOKEN` + `NORMA_WORKSPACE_ID`，宿主按 `MapWorkerBinding.desktop_workspace_id` 直接落盘，仅当该空间处于前台激活态时刷新内存视图。

## 5. Super + Worker 调用结果：改前 vs 改后

| 调用环节 | 改前（多节点 PTY 卡片） | 改后（一图一 ACP Worker · Parent/Subagent） |
|---|---|---|
| 派发指令 | `task assign --map --node` 逐节点派发；小事走无图裸派 | 统一建图（小事建 1 步极简图）；图级启动唯一 ACP Worker（`staff_auto_dispatch` 下 1 步图可直启） |
| 派发回执 | `{ status: "starting", card_id, dispatch_id }`；仅开画布卡，**未确认送达** | `{ status: "started"\|"resumed"\|"queued"\|"interrupted", map_id, run_id, backend, model, effort }`；JSON-RPC 确认送达 |
| 并发推进 | 幕僚开多张画布卡并行；同仓互扰或 15s 时钟超时批量标红 | 唯一 Worker 内部自启 Subagent 并行，并可并发把多个 AI 节点标为 `running` |
| 写图结果 | Worker 无写图权；结束时宿主被动写 `FinishedPendingReview` | 持 `BrainRole::MapWorker` Token 实时调用 `set-node-status` / `patch` / `expand-fog` |
| 过程介入 | 切到画布找终端卡手工输入，容易和自动投递打架 | 顶部状态栏直接看实时 Trace；补充指令进信箱排队（可立即打断），节点「聚焦/重试」保活打断，也可直接让 Super 转达 |
| 回合收口 | 每完成 1 个节点唤醒一次幕僚验收再派下一批，往返繁重 | Worker 连续推完所有就绪 AI 节点；仅在到 HITL/完成/报错停下时发回一次 Subagent 回报唤醒 Super 统一验收汇报 |
| 权限与提问 | 依赖画布终端内审批或 hook 捕提问，断链即 `NeedsAttention` | 项目多目录内自动放行；目录外/高危命令与提问经 `PermissionHost`/`WorkspaceQuestionHost` 转发聊天流并原路回传 |

## 6. 模块设计与接口变更

### 6.1 协议与纯域层（`crates/norma` + `crates/brain`，零 GPUI）

1. **协议扩展（`crates/norma/src/protocol/knowledge_map.rs`、`staff_ops.rs`）**
   - `KnowledgeMap` 新增静态配置 `worker_config: Option<MapWorkerConfig>`（`backend`、`model`、`effort`，`#[serde(default)]` 兼容旧数据）。
   - 新增独立运行态结构 `MapWorkerRun`（落盘至 `maps/<map_id>.worker.json`，不进 `KnowledgeMap`）与 `MapWorkerTraceEntry`（落盘至 `maps/<map_id>.trace.jsonl`）。
   - `norma brain map set-node-status` 新增 `--status running` 枚举值；新增 Super 操控本图唯一 Worker 的操作（启动/发信/聚焦/打断/换引擎）。
2. **地图状态机与持久化（`crates/brain/src/knowledge_map/`、`session_store/maps.rs`）**
   - `set_node_status` 允许 `NodeStatus::Running`（仅限 `actor == Ai` 且非 `Fog`/`Destination`/`Excluded`）；严格保留 `Me`/`Hitl`/`Destination`/`Excluded` 用户主权硬守卫。
   - `user_complete_map_node` / `user_exclude_map_node` / `user_restore_map_node` 全部补齐 `lock_workspace`。
   - `reconcile_orphaned_running_nodes`：启动加载地图时将无活跃进程的孤儿 `Running` 节点恢复为 `Ready`，同步收口 `.worker.json`。
3. **隔离角色与权限策略（`crates/brain/src/staff/gate.rs`、`acp/permission.rs`、`acp/antigravity_config.rs`）**
   - 新增 `BrainRole::MapWorker` 与 `MapWorkerBinding { desktop_workspace_id, map_id, run_id }`：
     - 仅允许 `Projects`、`Map(Get|Patch|ExpandFog|SetNodeStatus)`（强校验 `map_id == binding.map_id`）、受限频 `Report`；拒绝 `Wish`、`Task`、`Propose`、`History` 及跨图操作。
   - 新增 `WorkerPermissionPolicy`：多项目 `project_roots` 内读写与常规开发 Shell 自动放行；目录外读写与高危破坏性命令走 `PermissionHost` 转发聊天流挂起审批。

### 6.2 ACP MapWorker 运行时与宿主接入（`crates/brain/src/acp` + `crates/app/src/app/brain_host`）

1. **`AcpSession` 保活取消与双 Host 挂起（`crates/brain/src/acp/client.rs`、`questions.rs`、`permission.rs`）**
   - `prompt_observed` 支持 `WorkspaceQuestionHost`（真实回传 `accept` + 表单答案）与 `PermissionHost`（真实回传 `selected` + `optionId`），两者均携带 `map_id` 标识。
   - 新增保活取消路径：`session/cancel` 后通过 `drain_stale()` 排干尾包即可复用同一会话发下一轮 prompt（仅排不干时 `kill()` 并重建）。
2. **`MapWorkerManager`（`crates/app/src/app/brain_host/` 新模块）**
   - 按 `(desktop_workspace_id, map_id)` 托管唯一运行实例（含待收信箱队列 `inbox: VecDeque<WorkerInboxMessage>`、活跃取消信号、10 分钟闲置回收定时器）。
   - 多项目白名单：汇总 `map.area_id` 及全部未排除 `node.area_id` 的项目 `root` 传给 Claude `additionalDirectories` / Codex `writable_roots` / Antigravity `norma-worker` 回调。
   - 回合结束钩子：无论正常到达 HITL/终点、报错还是退出时存在未结算 `running` 节点，均记录结构化 `WorkerTurnReport`（含最终回复摘要、变更节点列表、残留 `running` 节点提示、错误码）并唤醒该工作空间的 Super（幕僚）统一验收与汇报。
   - 后台运行与退出清理：切换工作空间或手机后台关窗时不停止活跃 MapWorker；App 主动退出或用户手动停止/删除愿望时可靠取消并回收全部子进程与 Token。

### 6.3 UI 交互收敛（`crates/app/src/app/staff/`）

遵循 Apple 设计语言、Google Material 紧凑选择器、全主题状态反馈与中英文双语 i18n：

1. **建图「推进决策卡」（`workspace_decision_cards.rs`）**：仅显示一期 3 个 ACP 引擎（Claude Code / Codex / Antigravity），未安装置灰提示；联动复用 `composer_model_picker` 选择模型与思考强度。
2. **推进图顶部唯一 Worker 状态栏与可展开执行流（`knowledge_map_view.rs` + 新子模块）**：
   - 紧凑状态条：引擎/模型/强度胶囊、实时状态（运行中 / 等审批 / 等提问 / HITL 暂停 / 失败 / 已完成）、排队信箱计数，及操作按钮（展开执行流 / 暂停 / 继续 / 换引擎重派）。
   - 展开执行流：从内存 + `maps/<map_id>.trace.jsonl` 渲染思考、工具步骤与阶段输出；底部输入框默认排队发送补充指令，旁附「立即打断并发送」。多图指向同一仓库时显示柔和 `worktree` 提示。
3. **节点详情抽屉收敛（`knowledge_map_detail.rs` + `knowledge_map_actions.rs`）**：移除旧 `NodeDispatchConfirm` 弹窗与「查看画布」；就绪/失败 AI 节点提供「聚焦 / 重试此节点」（显式 `session/cancel` 打断并保活续跑）。
4. **聊天流多图审批/提问卡 & 全局雷达（`radar_panel.rs`）**：审批卡与提问卡带推进图标题胶囊区分来源；全局雷达活跃 Worker 墙一图一行展示各推进图 ACP MapWorker，点击直接定位推进图并展开执行流。

## 7. 分阶段实施与验证计划

1. **Phase 1 — 协议、域层与风控（TDD，零 GPUI）**
   - `crates/norma`：`MapWorkerConfig`/`MapWorkerRun`/`MapWorkerTraceEntry`、`SetNodeStatus::Running`、Super 控制 Worker 的协议操作与 CLI。
   - `crates/brain`：`set_node_status(Running)`、`user_*_map_node` 加锁、孤儿 `Running` 节点自愈、`BrainRole::MapWorker` 鉴权、`WorkerPermissionPolicy`、`antigravity_config` `norma-worker`、`AcpSession` 保活取消 + `WorkspaceQuestionHost` / `PermissionHost`。
   - 验证：`python3 scripts/task-build-cache.py shared -- test -p norma -p brain`。
2. **Phase 2 — `MapWorkerManager` 与宿主接入**
   - 实现 `MapWorkerManager`（1 图 1 进程、信箱队列、10 分钟闲置回收、多项目白名单、后台跨工作空间落盘、回合结束标准 Subagent 回报唤醒 Super）。
   - 更新 `endpoint/workspace_staff.rs` 按 Token 工作空间路由、收敛 `workspace_dispatch.rs`/`workspace_task_ops.rs` 与幕僚/Worker 提示词。
   - 验证：相关单元/集成测试 + `python3 scripts/check-resource-lifecycle.py`。
3. **Phase 3 — UI 收敛与双语打磨**
   - 推进决策卡 3 引擎+模型+强度联动、顶部 Worker 状态条与可展开执行流+信箱/立即打断、节点详情聚焦/重试、多图来源标注审批/提问卡、全局雷达迁移与 i18n 双语适配。
   - 验证：`cargo check -p app`、`python3 scripts/check-i18n.py`、`scripts/check-max-file-lines.sh`、`scripts/check-no-allow.sh`。
4. **Phase 4 — 真实桌面端验收**
   - 补充 `test/desktop-e2e/Scenarios/staff/` 场景，运行 `scripts/desktop-e2e.sh staff --visual` 多模态看图验收。
