# 幕僚 `/` 技能选择与 `/clear` 清空当前对话（中文蓝宝石之夜）

运行 `bash scripts/desktop-e2e.sh staff-skills-and-clear --visual`。逐张核对下表原图。

| 原图 | 必须核对 |
| --- | --- |
| `01-slash-menu.png` | 输入 `/` 后在输入框正上方弹出不透明斜杠菜单，列出 `/clear` 命令、全局技能 `demo-polish` 与项目技能 `demo-audit`；背景不透字，旧消息摘要与对话历史、左侧愿望及右侧推进图可见。 |
| `02-skill-and-plain.png` | 选中技能后带 `/demo-polish` 发送并完成技能回复；随后普通聊天正常完成且未带入技能正文。 |
| `03-missing-skill-error.png` | 调用不存在技能 `/missing-skill` 时显示明确错误横幅，输入框草稿未清空。 |
| `04-clear-confirm-modal.png` | 输入 `/clear` 回车后弹出确认弹窗，明示清空范围与保留项，取消按钮与确认清空按钮可辨。 |
| `05-after-clear.png` | 确认清空后中栏回到空白欢迎态，旧消息、工具记录、Worker 回报与摘要胶囊消失；左侧 `Keep Wish` 与右侧推进图完整保留。 |
| `06-after-restart.png` | 重启应用后仍为空白欢迎态，未恢复任何旧消息或旧摘要，新对话从空白上下文正常继续。 |
