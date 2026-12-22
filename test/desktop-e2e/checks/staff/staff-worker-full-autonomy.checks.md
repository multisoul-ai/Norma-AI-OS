# 推进图 Worker 完全自主模式

中英文分别核对 `staff-worker-full-autonomy`（中文墨黑）与 `staff-worker-full-autonomy-en`（英文蓝宝石之夜）的关键界面与隔离验证：

- `03-approval-pending.png`：常规派发后，中栏显示待审批卡与人工问题卡，右栏当前图 Worker 等待审批且显示「完全自主… / Full Autonomy…」入口，尚未开启。
- `04-full-risk.png`：点击入口弹出风险确认框，明确说明仅本图本次、包含待审批及后续请求、误删与信息泄漏风险、人工决策与终点验收保留及撤权即暂停；取消与授权按钮无截断、无重叠。
- `05-full-cancelled.png`：取消后确认框关闭，原审批卡与人工问题仍等待处理，没有生效标记，未产生任何 ACP 回执。
- `06-full-active.png`：仅本次授权后，确认框与审批卡消失，右栏同时展示「完全自主已开启 / Full Autonomy On」状态标签与「撤权并暂停 / Revoke & Pause」按钮，执行流可见宿主自动批准记录且只记录工具名，原人工问题仍保留未代答。
- `07-full-paused.png`：点击「撤权并暂停 / Revoke & Pause」后，右栏转为手动暂停，开启标记与撤权按钮消失，执行流可见撤权记录，审批卡和人工问题已撤下，没有恢复执行或交卷报错。
