# 工作空间级常驻幕僚单会话、多入口收敛与提示词驱动知识地图

## 决策

1. **每桌面工作空间唯一常驻幕僚会话（`StaffSession`）**：幕僚会话绑定 `desktop_workspace_id`，不再按对话或单项目新建 session；旧 `projects/<hash>/tasks.json` 保留原样只读，由独立只读解析器提供折叠「历史会话归档」。
2. **多入口收敛与串扰隔离**：Command Dock、语音转交与顶部灵动岛统一投递到当前工作空间的 `StaffSession`；`FinishedBatch` 拆分为 `staff_owned` 与 `unowned`，`Lane::Main` 忽略 `staff_owned` Worker；`Lane::Task` 失败不抛出干扰审批通道的 `BackendDown`；后台非激活工作空间的事件按项目自身 `desktop_workspace_id` 路由。
3. **提示词驱动知识地图拆解 + 后台强校验地图接口**：不写服务端硬编码拆解器。目标拆解与活地图演进完全通过系统提示词（`crates/brain/src/lane/staff.rs`）、托管 Skill（`norma-brain`）与低分辨率索引注入驱动 AI 完成；后台提供原子、乐观锁、强校验的 `BrainOp::Map`（`get`/`create`/`patch`/`expand-fog`/`set-node-status`）、`BrainOp::Wish` 与 `BrainOp::Projects` 接口及唯一权威存储 `KnowledgeMapStore`。
4. **长会话滑窗、消息分片与独立无权摘要**：对话消息改为 `session.json`（仅热元数据与活跃态）+ 分段追加 `messages-NNNN.jsonl`；UI 使用虚拟化分页永久可回溯；ACP 按 `max_turns = 30` / `task_idle = 300s` 轮换，后台摘要由无工具、无 token、权限全拒绝的独立 `AcpSession`（绕过 `StaffPool`）按 `summary_watermark_seq` 增量维护；手动软重置保留 `memory_summary` 与活跃愿望/地图/Worker。
5. **0 项目可用与休眠项目按需加载**：解耦 `SharedBrain` 启动与 `!members.is_empty()`，修复 `SharedHub` 自检探针，支持工作空间内未加载项目在派发时后台异步加载。

## 为什么

单任务多会话导致上下文割裂、无法统筹多项目，且单文件 `tasks.json` 随消息增长产生严重写放大与渲染深拷贝；主大脑与幕僚并存导致同一 Worker 失败重复语音播报；硬编码服务端规划器难以适配多模型与真实代码上下文，提示词拆解 + 后台确定性校验接口能兼顾智能推理与数据/拓扑不变量。

## 代价

- 需维护三 ID 区分（`desktop_workspace_id`、`area_id`、`project_workspace_id`）及 `(area_id, card_id)` 复合定位键。
- 后台摘要引入独立轻量 ACP 进程，需纳入统一资源生命周期回收。
