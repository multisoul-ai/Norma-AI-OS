# desktop-e2e 模块

## canvas

`canvas-card-panes --visual` 验收空画布、左右和上下嵌套终端、独立输入、长行折行、关闭补位与再次分屏、间距调整和上下限、跨语言重启恢复与回到网格。

`canvas-split-shortcuts --visual` 验收 `⌘R` / `⌘⇧R` 分屏预览槽与选卡浮层、方向原地切换与 `Esc` 取消、`⌘R → ⌘2`（Claude）与 `⌘⇧R → 3`（Codex）嵌套分屏、常规 `⌘1` 兼容顶层网格新建，以及中英文双主题浮层呈现。

## island

场景：`island-window`、`island-approvals`、`island-remembered-approval`、`island-native-approval-fallback`、`island-questions`、`island-hook-questions`、`island-hook-providers`、`island-artifacts`、`island-navigation`、`island-migration`、`island-settings`、`island-staff`、`island-staff-real`、`island-hotkey`、`island-redesign`、`island-proposals`。`island-hook-questions` 用脚本 Grok 走生产 hook，验收岛内选项、自由回复、终端收卡、英文 Needs you 和 native_first。`island-hook-providers` 用脚本 Kimi、ZCode、InfCode 验收各家 stdout 与终端收卡。

`island-redesign` 验收灵动岛 2.0 的收起宽度、完成通知、审批队列、运行中筛选和幕僚页。几何看原生窗口，画面对照 `docs/prototypes/archive/island-2/reference/`。

`island-proposals` 验收幕僚提议出现在「需要你处理」：计数为 2、未知 Agent 禁用派发并给出原因、派发进入目标卡片且提议消失、忽略后重启不再出现。中文深色与英文浅色各跑一次，岛本身保持深色。

## voice

场景：`voice-live-call`、`voice-live-acoustic`、`voice-doubao-direct`、`voice-command-budget`、`voice-settings-modes`。

`voice-settings-modes` 用 `--visual` 看语音指令、豆包 2.0、GPT-Live 在蓝宝石之夜和墨黑下的设置页。现行目录没有浅色主题。凭据行不回显 Key。通话场景不走模型看图。

## staff

`staff-worker-autonomy` / `staff-worker-autonomy-en` 用 `--visual` 验收三轮自主执行、搜索与技术提问不中断、只在终点验收。

`staff-worker-full-autonomy` / `staff-worker-full-autonomy-en` 用 `--visual` 验收单张推进图 Worker 完全自主模式：派发后默认以 `allow_once` 自动批准首个及后续工具请求，仅记录工具名。收起执行流保留人工问题，暂停即停止自动批准。

`staff-trace-input --visual` 用三项目、两张长表格和 120 条执行记录验收展开执行流后逐字输入的完整性、最新记录与耗时。

`staff-wish-history --visual` 用英文蓝宝石之夜与中文墨黑验收愿望清单标题历史入口、只读浮层、空态、长文折行、滚动与窄栏分层关闭，核对旧版备份原始字节。

`staff-knowledge-map` / `staff-knowledge-map-en` 用 `--visual` 验收工作空间单会话幕僚 V2 重构：顶部项目脉冲条、左侧愿望清单与只读归档、中栏单会话与地图更新胶囊、右栏知识地图（真实 `map create` 与 `map expand-fog`）、全屏横向放大图、决策记录、全局雷达及 `<1180px` 窄窗浮层抽屉，分别使用中文墨黑与英文蓝宝石之夜。

`staff-wish-radar` 用 `--visual` 验收全局执行雷达、筛选与定位决策、目标详情、归属切换和完成分组。

`staff-wish-lifecycle` 用 `--visual` 验收工作空间愿望行菜单、运行中保护禁用删除、删除确认弹窗（完整长标题折行与保留推进图/记录影响说明、可取消）、我的/Agent 愿望软删除与恢复、选中态迁移、最后一项空态、重启持久化、已删除分组开合、`ink-black`/`sapphire-night`/`graphite` 多深色主题与 920px/720px 窄栏抽屉。

`staff-chat-stop-copy` / `staff-chat-stop-copy-en` 用 `--visual` 验收空态、等待首字、流式回复、停止前后的过程展开/折叠，以及用户消息和幕僚正文跨行拖选后使用 Cmd+C/Cmd+V 与系统剪贴板。夹具尝试发迟到分片，并核对停止后落盘的正文及下一轮结果。现有主题以墨黑中文和蓝宝石之夜英文覆盖。

`staff-task-list-layout` / `staff-task-list-layout-en` 使用 `--visual` 验收幕僚任务侧栏的默认、选中、悬停、长标题、空筛选和窄窗折叠及展开，分别使用中文墨黑和英文蓝宝石之夜。

`staff-composer-images` / `staff-composer-images-en` 使用 `--visual` 定向验收输入框左侧加号、真实剪贴板图片缩略图及移除后的图标，保留发送箭头和快捷键提示；分别使用中文墨黑与英文蓝宝石之夜。

`staff-composer-model-menu` / `staff-composer-model-menu-en` 使用 `--visual` 验收工作空间幕僚输入栏底部模型与推理强度两个紧凑上弹菜单：默认态、开合、勾选、模型变更联动档位、不支持隐藏强度、超长名称截断与多行折行、窄栏适配、Esc/点外关闭、恢复默认、保留草稿/附件/回复及空能力目录空态；分别使用中文墨黑与英文蓝宝石之夜。

场景：`staff-workflow`、`staff-workflow-en`、`staff-opencode-dispatch`、`staff-archive`、`staff-archive-en`，均通过 `--visual`。`staff-archive` 在墨黑中文下覆盖悬停归档图标、头部归档、仍在进行的撤销提示、已归档入口与返回、新消息取消归档，以及全部/需要你/执行中不含已归档任务。`staff-archive-en` 用蓝宝石之夜覆盖同一流程的英文文案。现行目录没有浅色主题，paper-blue 会迁移成 ink-black。`staff-workflow` 覆盖新建任务、ACP 提议、用户采用、CLI 新建独立 Worker、生产 hook 结果落盘、自动阶段、手动保护、完成重开、右侧文件、全屏/Escape 与画布切换，并核对精简已派发卡、Worker 宠物头像（卡条/结果卡/需要你）、无工具步骤时的两行活动状态与长回复后的 24px 间距。`staff-opencode-dispatch` 覆盖无 SessionStart 的 OpenCode：第一次粘贴不确认，15 秒后需要你，重新投递仍是同一张卡。脚本只替代外部模型与 Agent；不得预写 TaskStore 或注入 App 内部任务状态。

`staff-tool-step-paths` 经 `--visual` 验收工具步骤列表：脚本 adapter 发出带 `locations` 的 Read、只有命令的 cd 与 rg，展开「已处理 3 步」后每行在工具名旁显示文件、目录或查询路径。

`staff-protocol-recovery` / `staff-protocol-recovery-en` 定向验证 OpenCode 原生 q0 问答、命令组合拒绝后的同会话纠正、双语格式错误反馈与提议唯一性，并连续录像。

`staff-proposal-layout` / `staff-proposal-layout-en` 用长中英混排说明与待采用建议，验收1280px、900px及恢复宽窗后的24px间距，以及标题、理由、指令、目标与按钮完整性；不执行归档或派发。

## agent

`agent-opencode-idle-status` 用 `--visual` 从工作空间进入画布，验证真实 OpenCode 1.19.3 原生 Build 的待开始、首次生成、工具等待回答、作答后生成与完成。模型响应来自本机夹具。
