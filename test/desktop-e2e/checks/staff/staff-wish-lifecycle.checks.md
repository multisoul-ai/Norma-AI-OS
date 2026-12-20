# staff-wish-lifecycle 看图验收清单

> 现行 Norma OS 主题目录仅保留 6 套深色主题（`paper-blue` 等浅色 ID 会由 `ThemeId::from_saved_id` 迁移为 `ink-black`），本场景以 `ink-black`、`sapphire-night` 与 `graphite` 三套深色主题覆盖默认、开合、长标题折行、空态与窄栏。

1. `01-default-dark-wrapping.png`：`ink-black` 默认态；每条愿望右侧静态可见 `⋯` 按钮；长标题 Agent / 个人愿望均自然多行折行、无重叠裁切；无 `已删除` 分组；右侧展示默认推进图。
2. `02-menu-running-protected.png`：运行中愿望弹出菜单；`删除愿望` 呈禁用态并显示「任务执行中，暂不可删除」，不中断任务。
3. `03-menu-open-agent.png`：常规 Agent 愿望弹出菜单；展示「标记为已完成」「交给 Norma」及分隔线下方红色「删除愿望」。
4. `04-delete-confirm-modal-long.png`：删除确认弹窗；完整多行展示超长愿望标题（无省略号截断）、归属与已建图标签、保留推进图与记录及可恢复的影响说明，含「取消」「确认删除」按钮。
5. `05-deleted-toast-and-selection.png`：确认删除后底部出现带「恢复」按钮的高对比度提示条；选中态自然迁到下一活跃愿望；左侧出现折叠态 `▸ 已删除 (1)`。
6. `06-deleted-section-expanded.png`：展开 `▾ 已删除 (2)`；展示已删除的 Agent（带「保留推进图」标签）与个人「我」愿望，长标题折行清晰，带行内「恢复」与右侧 `⋯` 按钮。
7. `07-restarted-sapphire-persisted.png`：重启应用并切到 `sapphire-night` 主题；删除结果持久化保留，底部保持折叠 `▸ 已删除 (2)`。
8. `08-restored-after-restart.png`：重启后恢复带推进图的 Agent 愿望；重新回到「推进中的目标」并聚焦，右侧推进图完整重连，`已删除` 计数降为 `(1)`。
9. `09-narrow-delete-modal.png`：`graphite` 主题 + 920px 窄窗下的删除确认弹窗；居中留边、长标题折行与按钮无裁切。
10. `10-empty-after-last-delete-wide.png`：扩宽到 1360px 后确认删除最后一项进入活跃清单空态「还没有愿望，在上方输入一条开始规划。」，保留 `▸ 已删除 (1)`，且右侧推进图面板可见为空态（不误显已删推进图）。
11. `10b-preserved-decisions.png`：切至右侧「决策记录」标签页，确认已删愿望对应的决策记录完整保留。
12. `11-narrow-overlay-drawer-deleted.png`：720px 窄窗浮层愿望清单抽屉；空态 + 展开的 `▾ 已删除 (1)` 长标题折行、标签与按钮完整不重叠。
13. `12-restore-error.png`：只读隔离目录模拟落盘失败后，愿望清单内展示可关闭的失败提示条，原愿望仍保留在「已删除」分组内。

补充检查包括 Esc 关闭菜单（`02b-menu-closed.png`）、取消后保留选择（`04b-cancelled.png`）、收起已删除分组（`06b-collapsed.png`）与重启后恢复个人愿望（`08b-restored-me.png`）。各阶段对比两张推进图和决策文件原始字节。浅色主题因产品目录已退役并自动迁移为 `ink-black`，仅在 Rust 单元测试中校验浅/深全套主题交互 token，真实 App E2E 诚实记录为未验项。
