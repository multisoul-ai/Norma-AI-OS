# Norma OS 领域术语表（GLOSSARY）

本表定义跨 crate、协议与设计文档使用的权威领域术语，避免同义词和历史命名漂移。

| 术语 | 标识 | 定义与边界 |
|------|------|------------|
| 桌面工作空间 | `desktop_workspace_id` | 用户在 Norma OS 中打开的工作空间容器，管理 0 个或多个项目画布。不可与旧 `BrainScope` / `Task.workspace_id` 中单项目画布键混用。 |
| 项目画布 | `area_id` | 桌面工作空间内的单个项目画布（对应 `desktop_project_areas.id`），可能已加载进内存 `sessions` 或处于未加载（休眠）状态。同一仓库路径可在工作空间打开多个画布，不能仅凭目录名或路径唯一标识。 |
| 项目仓库标识 | `project_workspace_id` | 单项目画布拼接键 `desktop:<desktop_workspace_id>:<area_id>`，用于单画布路由与历史归档只读定位。 |
| 幕僚单会话 | `StaffSession` | 绑定单个 `desktop_workspace_id` 的唯一常驻对话会话，统一承接幕僚页、Command Dock、语音转交与灵动岛入口。 |
| 愿望 | `Wish` | 左侧清单中的长期目标或待办，归属分 `Me`（用户自己做，含用户明确说「提醒我…」时幕僚新建的未勾选项）与 `Agent`（交给幕僚/Worker 推进）。`area_id: Option<String>` 为 `None` 时表示「多项目」。 |
| 知识地图 / 终点 | `KnowledgeMap` / `Destination` | 挂在某条愿望下、采用 Wayfinder 方法论构建的活 DAG 地图（每条愿望至多 1 张，规划与执行合二为一）。拆解与演进由提示词驱动 AI 完成，后台仅提供强校验的结构化读写接口与唯一权威存储。 |
| 派发授权 | `MapWorkerGrant` | 用户交给幕僚的目标、适用对象和完成目标所需的操作范围。幕僚拆分步骤、Worker 续跑或更换引擎都不会扩大这个范围。 |
| 目标验收 | — | 用户根据交付物和验证证据判断整项目标是否达成。中间步骤的结果由幕僚核对。 |
| 地图节点 | `MapNode` | 知识地图中的原子单元，解耦为语义类别 `category`（`Research`/`Grilling`/`Prototype`/`Execution`/`Fog`/`Destination`）、执行主体 `actor`（`Ai`/`Hitl`/`Me`）与 7 态生命周期。 |
| 战争迷雾 | `Fog` | 尚未调研清楚、暂无法精确陈述问题或任务的未知区间节点；后续由提示词驱动 AI 调用 `map expand-fog` 原子展开并自动重写下游依赖。 |
| 地图结论索引 | `decisions_so_far` | 属于某张 `KnowledgeMap` 的低分辨率知识索引（每完成 1 个节点记 1 行结论摘要与产物链接），服务于目标认知传承与 AI 上下文注入。 |
| 决策记录 | `DecisionRecord` | 面向用户可审计、可回跳、可纠偏的永久动作账本，落在工作空间级 `staff_decisions.jsonl`（同步镜像主大脑/审批关键决策）。 |
| 主大脑 | `Lane::Main` | 全局后台通道，负责审批助手、未托管卡片与跨工作空间全局事件，忽略幕僚管辖（`staff_owned`）的 Worker。 |
