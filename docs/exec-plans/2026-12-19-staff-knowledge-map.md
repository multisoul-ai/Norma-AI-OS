# Norma 幕僚模块重构（单会话 + 愿望清单 + 提示词驱动知识地图 + 决策记录）执行规格

- **状态**：实施中（基于 `origin/dev` `afbc0a96`：GPUI `0.3.0` + `gpui-kit 1.0.0` + Rust `1.100.1` + 支持 `ClaudeCode`/`Codex`/`OpenCode`/`Antigravity` 四后端）
- **关联 ADR**：[ADR-0029](../adr/0029-bind-brain-roles-by-token-and-authorize-staff-commands-in-host.md)、[ADR-0030](../adr/0030-staff-reply-single-render-path.md)、[ADR-0031](../adr/0031-workspace-staff-single-session-and-knowledge-map.md)、[ADR-0032](../adr/0032-staff-workspace-sandbox-and-authorization.md)
- **领域术语**：[GLOSSARY.md](../../GLOSSARY.md)
- **规范细则**：完整 32 项决议（D1–D32）与协议/UI/验收契约详见原隔离定稿 `artifacts/staff-redesign-prototypes-2026-12-18/spec.md`（V2.1），本执行计划同步落地如下里程碑与验收边界。

## 关键架构约定

1. **三 ID 严格分离**：`desktop_workspace_id`（桌面工作空间）、`area_id`（项目画布）、`project_workspace_id`（`desktop:<ws>:<area>` 兼容键）；跨项目运行态统一使用 `(area_id, card_id)` + `dispatch_id`。
2. **提示词驱动知识地图 + 后台强校验接口**：
   - 系统提示词（`crates/brain/src/lane/staff.rs`）与 `norma-brain` Skill（`crates/norma/src/orchestration/brain_skill.rs`）驱动 AI 主动建图（D30）、以名代号、识别战争迷雾并在推演中持续更新地图。
   - 后台提供 `BrainOp::Map`（`get`/`create`/`patch`/`expand-fog`/`set-node-status`）、`BrainOp::Wish`（`list`/`create`/`update`）、`BrainOp::Projects`，并升级 `StaffOp::Assign`/`Propose` 支持 `--project`/`--map`/`--node`/`--replaces`/`--owner-of-proposal`；返回可自纠结构化回执并通过 `StaffEvent::MapUpdated` 实时刷新 UI。
3. **三方写入所有权**：AI 经地图接口维护拓扑/迷雾/自做节点结论与待验收结案；宿主自动绑定 `Running`/`WaitingHitl`/`FinishedPendingReview`/`Failed`；用户独占 `Me`、无待答提问 `Hitl`、排除与手工兜底确认；Rust 层硬拦截越权。
4. **安全与存储边界**：`crates/brain` 保持零 GPUI / 零 SQLite；`session.json` + 分段追加 `messages-NNNN.jsonl` + `wishes.json` + `maps/<map_id>.json` + 永久 `staff_decisions.jsonl`；纯只读 `LegacyTaskArchiveReader`；`sandbox/` 空 `cwd` + 项目根 `canonicalize()` 读写 + 非串联只读检索 Shell 白名单（D32）；SQLite `brain_actions` 迁增 `desktop_workspace_id`、`project_name_snapshot` 与索引。
5. **UI 与 GPUI 0.3.0 / gpui-kit 1.0.0 约束**：
   - 适配 `ThemeId::ALL` 6 套深色主题与中英文双语 i18n；`gpui::list` 虚拟化与跨页锚点定位；内层非滚动容器 `on_children_prepainted` 减 `canvas` 原点自绘连线/箭头/迷雾；圆角子层自绘外侧圆角；`<1180px` 窄窗浮层抽屉；后台 `norma present` 非打扰 Toast；放大全屏横图支持 1:1 平移与 `0.65` 下限 Fit-to-View；遵守 `scripts/check-staff-list-type.py`。

## 实施里程碑

- **M0**：独立 worktree 建仓 + 文档/术语/ADR 落位 + 共享构建缓存基线校验
- **M1**：`crates/norma` 协议/CLI + `crates/brain` 纯域 `knowledge_map` 引擎（TDD）
- **M2**：单会话分片存储 + 只读旧归档 + 沙盒/Token/Pool/Policy/只读 Shell + `crates/storage` migration（TDD）
- **M3**：三层提示词 & Skill + `PromptCursor`/独立无权摘要 + 多入口收敛 & `brain_host` 联动（TDD）
- **M4**：GPUI 0.3.0 / `gpui-kit 1.0.0` 三栏界面、知识地图绘制、6 套深色主题与双语 i18n
- **M5**：真实 macOS App `desktop-e2e --visual`（`test/desktop-e2e/Scenarios/staff/`）+ 独立多模态看图复核
- **M6**：全套 11+ 静态门禁 + 2 路独立对抗式 Code Review + 验收报告与缓存回收
