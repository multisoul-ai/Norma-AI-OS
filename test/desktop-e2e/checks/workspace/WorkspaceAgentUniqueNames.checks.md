# WorkspaceAgentUniqueNames 视觉检查

OCR 断言卡片标题，SQLite 断言保证两个项目定义库名称不重复、旧重名只改较新的一方；下面的图由 Agent 打开原图判断「符合 / 不符合 / 不确定」。

| 截图 | 要看到 | 不应看到 |
| --- | --- | --- |
| `01-beta-new-card.png` | Beta 画布上新建的 Codex 卡片标题为 Bella | 标题为 Alan（与 Alpha 撞名） |
| `02-beta-repaired.png` | 预置重名后重启，Beta 卡片标题已改为 Bella | 仍显示 Alan |
| `03-alpha-kept.png` | Alpha 卡片标题仍为 Alan | Alpha 被改名 |
