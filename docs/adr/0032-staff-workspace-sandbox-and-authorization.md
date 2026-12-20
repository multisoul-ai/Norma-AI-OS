# 幕僚工作空间沙盒读写、只读检索 Shell 白名单与三方写入主权

## 决策

1. **强身份绑定与槽位隔离**：`StaffTokens` 绑定 `(desktop_workspace_id, session_id)`（每工作空间唯一 UUID），`StaffPool` 全量槽位按完整 `SlotKey` 索引；`endpoint.rs` 对全部 `BrainOp` 统一校验活跃回合、`desktop_workspace_id` 与 `--project <area_id>` 归属。
2. **工作空间独立空沙盒 `cwd` 与项目文件读写**：ACP 进程 `cwd` 从全局 `~/.norma/brain/global` 迁至 `~/.norma/brain/workspaces/<ws-hash>/sandbox/`（不含 `session.json`/token）。`permission.rs` 放行当前工作空间各项目根内的 `Read`/`Write`/`Edit`/`Glob`/`Grep` 及 `sandbox/.tmp-*.json` 载荷写入（≤256 KiB，解析后自动清理），统一经 `canonicalize()`（含新建文件父目录）校验，严禁触碰 `~/.norma/brain/**` 其他文件或其他工作空间；同步支持 Claude Code、Codex、OpenCode 与 Antigravity CLI（`agy acp`）四个后端，并在 `codex_loader.mjs` 深度合并 `shell_environment_policy`。
3. **分级只读检索 Shell 白名单**：除 `norma brain ...` CLI 外，`staff_shell.rs` 额外放行当前工作空间项目根内的单条非串联只读检索命令（`git status`/`log`/`diff`/`show`/`branch --list`、`rg`、`ls`、`find` 禁 `-delete`/`-exec`、`cat`/`head`/`tail`/`wc`/`tree`）；严禁管道、重定向、命令串联与写/构建/测试类命令（此类仍派 Worker 执行）。
4. **用户主权下沉至 Rust 策略与存储层**：`policy.rs` 与 `KnowledgeMapStore` 硬性拦截 AI 勾选/修改/删除 `Me` 愿望/节点、替答 `Hitl`、自动排除节点、伪造 `Running`、覆盖在跑 Worker 与调用 `task phase`/`archive`；允许用户在对话中明确要求提醒时由 AI 创建未勾选的 `Me` 愿望。
5. **派发与提案策略收口**：移除连续自动派发 5 次上限（保留高危类别、模糊/跨项目路由、`Hitl` 与 `policy_overrides` 拦截）；移除跨项目全量 `supersede_stale_proposals()`（默认保留旧提案，仅显式 `--replaces` 或同 `(area_id, agent, normalized_title)` 去重替换）；Worker 正常退出先标「待验收」唤醒幕僚核查后调 `map set-node-status` 标绿（UI 留用户手动确认兜底）。

## 为什么

原 `cwd` 指向全局 `brain/global` 且仅做词法检查存在跨工作空间数据泄露与符号链接逃逸风险；原 `StaffTokens` 与 `StaffPool` 在多工作空间单会话下会发生令牌串用与跨空间驱逐；仅靠 prompt 约束无法保证 `Me`/`Hitl`/排除权限不被模型越权修改；同时调研拆图需要安全的文件读写与只读检索能力，否则被迫频繁拉起 Worker 拖慢体验。

## 代价

- 工作空间增删项目时需刷新白名单并重建幕僚 ACP 会话。
- OpenCode 等后端缺少硬工具沙盒，需在文档与设置中明确标注后端能力差异。
