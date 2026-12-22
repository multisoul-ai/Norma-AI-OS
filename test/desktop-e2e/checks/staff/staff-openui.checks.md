# 幕僚 OpenUI 只读面板

在 macOS 用 `bash scripts/desktop-e2e.sh staff-openui --visual`。测试使用两个独立工作空间和本地模拟消息。
`dark` 和 `light` 表示原生摘要和独立阅读窗的外观。宿主保持墨黑。以下各组均须读原图。

| 图名（不含 .png） | 判据 |
| --- | --- |
| chat-dark、chat-light | 加粗正文后依次出现三张带模拟标记的摘要，标题和计数对齐，操作与输入框不重叠。 |
| {dark,light}-report | 通过 3、失败 1、未覆盖 2，文字与图标相符。 |
| {dark,light}-comparison | 独立阅读窗、侧栏预览、内嵌交互表单分别为推荐、备选、暂缓，没有决策按钮。 |
| {dark,light}-progress | 两项完成、一项进行中、一项待开始，2 / 4 与半满进度条一致。 |
| 各面板后缀 -narrow、-scroll | 370 × 472 点下长文换行、状态与正文分开。聚焦正文后按空格，报告和进度可看见末项，方案一屏可读。 |
| {dark,light}-expanded、{dark,light}-collapsed | 原生迁移明细显示全部四项并正确折行，收起后恢复三个入口。 |
| returned、replay、reopened | 从面板返回，主窗可输入未发送的 draft QA。英文重启保留中文标题，没有自动开窗。手动再开显示英文状态与原始进度。 |
| fallback、fallback-light | Nova 的非法 action 仅以文本出现，三个合法空摘要均不带历史计数。 |
| empty-{dark,light}-{report,comparison,progress} 及各自 -narrow | 三种英文空状态各自对应标题，模拟标识和返回按钮完整，无虚构的结果、进度条和执行控件。 |

每次关闭确认面板窗口号消失且主窗口仍在。切换工作空间时保留旧面板，等待 Nova 加载后确认旧面板消失。测试结束核对两个工作空间的消息日志与初始字节一致。
