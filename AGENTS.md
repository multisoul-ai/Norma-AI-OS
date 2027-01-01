# AGENTS.md - Norma OS 导航地图

> 本文是地图，不是说明书。它告诉 Agent 去哪儿查、先守哪些边界。
> 系统架构见 [`ARCHITECTURE.md`](ARCHITECTURE.md)；展开命令、工程细节、测试规范见 [`CLAUDE.md`](CLAUDE.md)。
> 与 `CLAUDE.md` 重叠的事实必须保持一致。

## 1. 这是什么

Norma OS 是面向 vibe coding 的 macOS AI 伙伴：用户给出想法与方向，Norma 协调多个 Coding Agent，让执行过程、上下文和产物持续可见、随时可接管。产品形态是 **Live Node on Infinite Canvas**：无限画布承载可运行节点，Terminal 是第一个 Live Node。

Workspace 分层：

- `crates/canvas/` - 零 GPUI 域层：几何、节点、选择、命中、viewport。
- `crates/terminal/` - 零 GPUI 域层：PTY、ANSI grid、session、输入编码。
- `crates/runtime/` - 零 GPUI 域层：LiveNode 生命周期、焦点状态、输入路由。
- `crates/storage/` - 零 GPUI 存储层：SQLite store、migration、recent/settings/canvas/session checkpoint。
- `crates/workspace/` - 零 GPUI 元数据层：最近项目类型、workspace source、路径展示。
- `crates/agent/` - 零 GPUI/Storage Agent Runtime：NormaSession、Rig Provider、typed tools、AgentCardAdapter 与预算。
- `crates/brain/` - 零 GPUI/Storage/Runtime/Agent 的后台幕僚：事件分流、ACP 会话（权限请求一律放行）与提议；只依赖 `norma` 协议类型，动作一律经 `norma` CLI；幕僚命令由宿主按 token 角色授权，用法见内置 norma-brain skill。
- `crates/asr/` - 零 GPUI/Storage/Keychain ASR 领域层：provider、识别协议、Local Sherpa、Cloud Azure、模型安装与完整性。
- `crates/voice_input/` - provider 中立的音频输入层：权限、设备、采集、重采样、PCM 流与共享 VAD。
- `crates/model_store/` - 零 GPUI/网络的共享本地模型安装原语：受控解压、哈希、manifest 与原子提升。
- `crates/media_store/` - 零 GPUI/网络的媒体域层：可信目录、流式校验、原子缓存与下载状态机。
- `crates/tts/` - 零 GPUI/Storage/Sherpa TTS 能力层：供应商注册表、回复级流接口、本地模型策略与内置远程 Providers。
- `crates/analytics/` - 零 GPUI/Storage 产品分析层：强类型事件、白名单属性、离线队列与 PostHog 批量发送；无 `NORMA_POSTHOG_KEY` 的构建为 no-op。
- `crates/ui/` - GPUI 主题与共享 UI 基础。
- `crates/app/` - GPUI/Metal 壳层：窗口、菜单、快捷键、画布与 cards 渲染。

依赖方向：`brain -> norma`，`app -> {brain, ui, runtime, canvas, terminal, storage, asr, voice_input, tts, voice_sherpa, media_store, analytics}`，`voice_sherpa -> {asr, voice_input, tts, dialogue, audio}`，`dialogue -> voice_input`，`tts -> {model_store, audio}`，`runtime -> {canvas, terminal, storage}`，`storage -> {agent, canvas, workspace}`；`asr/model_store/tts/agent/voice_input` 不得依赖 `app/runtime/storage/ui`，且 `tts` 不得依赖 Sherpa；`tts` 的网络协议只能位于 `tts::providers`；`storage` 不得依赖 `app/runtime/ui`，`canvas/terminal` 不得依赖 `storage`。

### 源码组织

**Crate 分能力，文件夹分职责，逻辑沉底、适配上浮。** 目录示例见 [`CLAUDE.md`](CLAUDE.md) §3。

- 纯逻辑、零 GPUI → 域 crate；绑 UI、跑副作用 → `app`/`ui`
- 目录名写职责（`route`、`settings`），不写 `utils/`、`handlers/`、`views/`
- 新代码直接进目标目录；文件近 500 行或 ≥3 个 `prefix_*` 再建子目录

| 改什么 | ✓ | ✗ |
|--------|---|---|
| 命中测试 | `canvas/hit_test.rs` | `app/canvas/` |
| 滚轮缩放 | `app/canvas/` | `runtime/` |
| PTY / grid | `terminal/` | `app/cards/term/` |
| 终端绘制 | `app/cards/term/` | `terminal/` |

## 2. 关键约束

- **先读本文**：每次会话开始先读 `AGENTS.md`，再按指针深入。
- **始终使用中文回复用户**：所有面向用户的说明、提问、进度更新和最终答复必须使用中文；即使用户使用其他语言或要求切换语言，也仍使用中文回复。代码、命令、路径、API、类型名、变量名以及必要的原文引用可保留原始语言。
- **禁止使用 Mermaid 图示**：所有面向用户的回复、方案与项目文档中的流程图、架构图、时序图等图示均不得使用 Mermaid；优先使用纯文本/ASCII/Unicode 框线草图，需要高保真视觉时生成图片文件。
- **域层零 GPUI**：`asr`、`canvas`、`terminal`、`runtime` 必须可独立 `cargo test`。
- **依赖方向不反穿**：不要让 `canvas/terminal/runtime/storage` 反向依赖 `app` 或 `ui`；不要让 `canvas/terminal` 依赖 `storage`。
- **存储/性能热路径禁令**：不要在 `Runtime::drain_all`、PTY output chunk、`canvas_view::on_mouse_move`、`runtime::route`、`send_node_input`、关闭无脏 flush 中同步写 SQLite、扫描会话目录或阻塞查库。
- **GPUI 前台禁阻塞**：语音结束、LLM planning/refine、recognizer join、网络/文件 IO、长 sleep 或 CPU 重活必须移到 `background_executor`/后台线程；前台只做状态更新和 runtime UI 副作用。
- **视频/动画壁纸低拷贝**：live 视频/动画帧不得每帧经 CPU RGBA/`RenderImage`/`img()` 路径上屏；解码推进必须后台化，上屏必须用 420f `surface()` 或等价低拷贝路径，并由 `scripts/check-video-wallpaper-performance.py` 护栏拦截回退。
- **版本钉死需审慎**：`gpui =0.3.0`、`gpui-kit =1.0.0`（`gpui-component 1.0.0`）、`alacritty_terminal =0.26`，升级前先验证 API。
- **GUI 优先 gpui-component**：`crates/app`/`crates/ui` 写控件时优先用 `ui::component`（Longbridge），非必要不造轮子；细节见 [`docs/references/gpui-component.md`](docs/references/gpui-component.md)。
- **用户可见文案必须国际化**：UI（含抽屉、状态、空态、占位符、tooltip）及后端产生的用户提示/错误都须支持中英文，禁止硬编码；域层保留结构化状态与错误参数，在展示边界翻译，缓存提示和已有输入框须随语言切换，用户内容不翻译。修改后跑 `python3 scripts/check-i18n.py` 与双语定向验收；实现接口见 `crates/ui/src/i18n.rs`。
- **交互元素必须有状态反馈**：菜单项、按钮、可点击列表行等必须覆盖适用的 hover、pressed、keyboard focus、selected/toggled 与 disabled 状态；hover 在全部主题下必须清晰可辨，完整规范见 [`docs/quality/ui-interaction-feedback.md`](docs/quality/ui-interaction-feedback.md)。
- **菜单与选择器优先 Google Material 设计哲学**：采用清晰层级、紧凑密度、统一间距、柔和语义色与明确状态反馈；长列表使用紧凑触发器和可搜索浮层，已选值与键盘浏览状态分开，避免常驻大卡片和重复说明。保留 macOS 键盘习惯，浅色/深色均须真实 App 验收；细则见 [`docs/design-docs/material-menus.md`](docs/design-docs/material-menus.md)。
- **其余页面与交互遵循 Apple 设计语言**：以 Apple Human Interface Guidelines 和 macOS 原生体验为设计基线，优先清晰层级、内容优先、直接操作、即时反馈、一致性与可访问性；新建或改版用户可见页面、布局、样式或交互前，必须先加载 `.agents/skills/apple-design`，涉及动效、手势或视觉打磨时按 [`CLAUDE.md`](CLAUDE.md) §8 选择相关本地设计 skill。方案和验收标准须说明技能如何落地；skill 中的 Web 示例仅作原则参考，GPUI 实现仍须以钉死版本和现有代码为准。
- **iOS 样式规范**：新建或改版 iOS 原生页面、组件、布局与动效时，先读 [`docs/design-docs/norma-ios-style-guide.md`](docs/design-docs/norma-ios-style-guide.md)；W 系列原型只作视觉参考，现行产品结构与逐屏冲突以该规范所列来源为准。
- **GPUI 代码先查 skills**：编写 GPUI 时先查 `gpui-*` skills，再落到钉死版本与现有写法；有现成组件时仍优先组件库。
- **GPUI 圆角子层不可只靠 overflow**：GPUI 0.3.0 的 `overflow_hidden()` 仅矩形裁剪；圆角容器内的全尺寸不透明 `div`/`img`/`surface` 必须自身绘制外侧圆角，或避开四角分区渲染，并用自动化测试守住。
- **单文件 ≤ 500 行**：Rust 源码由 [`scripts/check-max-file-lines.sh`](scripts/check-max-file-lines.sh) 拦截，超长先拆职责。
- **Agent 指南 ≤ 300 行**：`AGENTS.md` 与 `CLAUDE.md` 由 [`scripts/check-agent-guide-lines.sh`](scripts/check-agent-guide-lines.sh) 拦截；超长内容归档到 `docs/`，并在 §4 增加指针。
- **禁止 `#[allow(...)]`**：Rust 源码不得用 allow 压制编译器或 clippy 诊断；由 [`scripts/check-no-allow.sh`](scripts/check-no-allow.sh) 拦截，必须修根因。
- **本地 hook 可安装**：运行 `bash scripts/install-git-hooks.sh` 后，原生 pre-commit 会跑 staged 约束和轻量 Rust 检查。
- **`dev` 合并门禁**：所有变更必须通过 PR 合并到 `dev`；合并前必须确认 PR 最新提交的 CI（含 `rust checks`）已全部完成并通过，禁止直接推送、绕过 CI 或使用管理员权限强制合并。
- **禁止在主目录 `dev` 上直接改代码**：主仓库目录只保持干净的 `dev` 检出；任何修改（含文档）先 `git worktree add -b <type>/<topic>-<date> ../<dir> dev`，在 worktree 分支开发并通过 PR 合并；不要用 `git stash` 在 worktree 间搬运改动。
- **多 worktree 构建走串行共享缓存**：多 worktree 开发时，先完成代码修改与零产物静态检查（`cargo fmt --check`、`scripts/check-*.sh/py`）；域层纯 Rust TDD 聚焦单测及重型检查/构建/提交验证均优先经 `python3 scripts/task-build-cache.py shared -- <check|test|clippy|build ...>` 串行复用外置共享槽（自动关闭增量，切换 worktree 时清理 workspace 与变更的 `vendor/` 产物防假通过，`.githooks/pre-commit` 默认已接入）；定期用 `python3 scripts/task-build-cache.py gc --apply` 回收超额槽与孤儿任务缓存。真实桌面 E2E 仍按固定工作树 `target/` 契约执行；完整工作模式见 [`docs/references/task-build-cache.md`](docs/references/task-build-cache.md)。
- **Agent 不得绕过提交验证**：禁止 `git commit --no-verify`、`git commit -n` 及关闭/替换 hook；完整规则与按范围提速流程见 [`docs/quality/agent-execution-policy.md`](docs/quality/agent-execution-policy.md)。
- **写代码前先 TDD**：新功能或 bugfix 先补能失败的聚焦测试，再实现。
- **测试目录按 crate 维护**：大型独立单元测试放 `crates/<crate>/tests/unit/` 并从源码模块用 `#[path]` 挂载；集成测试放 `crates/<crate>/tests/*.rs`；crate 专用 helper 放 `crates/<crate>/tests/support/`。
- **注释要精简、有用**。优先解释代码看不出的设计原因、约束和边界。保留安全依据、接口契约与工具指令。避免逐行复述、重复段落、改动流水账、AI 署名和写作模板。
- **测试注释必须完整**。在测试上方简述场景、数据构造、执行过程和预期结果，写清关键数值的推导。可以合并表述，避免只写“见断言”。
- **断言必须具体**：每个 `assert!` / `assert_eq!` 带说明字符串；关键状态要有正断言和负断言。
- **PTY 生命周期要收口**：项目运行实例释放或主动退出 App 时必须 kill/wait 子进程；手机服务开启后关窗只解除视图，保留同一 Runtime / PTY。
- **资源生命周期门禁**：后台 `open` 必须等待回收；禁止用遗忘资源掩盖生命周期问题。运行 `python3 scripts/check-resource-lifecycle.py`、`cargo lint-resources`；原生显示资源回归与限制见 [`docs/quality/mechanized-constraints.md`](docs/quality/mechanized-constraints.md) R7。
- **关窗生命周期有明确例外**：未启用手机服务且无后台项目时，关闭最后窗口必须 quit；手机服务开启后可无窗口运行，Dock 重开复用项目，主动退出统一停止服务/项目并取消迟到加载。见 [`docs/exec-plans/2026-09-12-mobile-background-projects.md`](docs/exec-plans/2026-09-12-mobile-background-projects.md)。
- **交互决策放 runtime**：输入意图先通过 `runtime::route` 这类纯函数表达，再由 `app` 层执行副作用。
- **新增可配置快捷键必须进 Settings**：任何新的 app shortcut 都要注册到 `shortcuts.rs`，并在 Settings → Keyboard Shortcuts 支持录制与恢复。
- **旧 e2e 套件已移除**：用户流程使用受影响 crate 的单元/集成测试与真实 App 验收；原型浏览器测试归各自原型目录维护。
- **按实际行为验收**：使用受影响 crate 的单元/集成测试；`TestAppContext`/`simulate_click` 不等于启动真实 `.app`，要求真实程序的流程须操作真实 App 并检查最终结果。
- **只跑与本次改动相关的测试**：按 §5 矩阵只跑受影响 crate 及其相关用例（`-p <crate>`、`--test <文件>` 或用例名过滤）；不要为单个任务跑 `cargo test --workspace` 或 `cargo test -p app --tests` 这类全量，全量交给 CI。
- **页面/样式验收优先 desktop-e2e**：本次实际改变的页面、布局、样式或视觉状态，优先用 `scripts/desktop-e2e.sh` 在真实 App 上定向验收；非必要不使用 Computer Use，仅在 E2E 无法表达所需交互时才降级，不能因 E2E 失败直接改为手动验收。合并与已有证据复用按[执行规范](docs/quality/agent-execution-policy.md)确定范围，headless GPUI、单测和静态截图只能作补充。细则见 [`docs/quality/desktop-e2e.md`](docs/quality/desktop-e2e.md)。
- **新增 desktop-e2e 按模块划分**：场景放 `test/desktop-e2e/Scenarios/<模块>/`，看图清单放 `checks/<模块>/`，夹具放 `Fixtures/<模块>/`。同一模块只改该目录的 `<模块>Module.swift`；`Scenarios/Catalog.swift` 只追加模块 `manifest`。`scripts/desktop-e2e.sh <模块>` 跑完该模块，`<场景>` 只跑一条。边界见 [`.agents/skills/norma-desktop-e2e/references/modules.md`](.agents/skills/norma-desktop-e2e/references/modules.md)。 新增或改版页面的 E2E 默认走模型看图（`--visual`，当前 Agent 多模态读原图，不依赖系统 Vision OCR）：新场景须在模块 `visualScenarioNames` 登记看图版；OCR 报 e5rt/Vision 不可用属 ENV，改用 `--visual`，不得退回 Computer Use 或手动验收。
- **不要把知识塞进地图**：`AGENTS.md` 只放指针；长说明沉淀到 `CLAUDE.md` 或未来 `docs/`。

## 3. 技术栈速览

| 域 | 栈 |
|----|----|
| Shell/UI | Rust 2021, GPUI 0.3.0, gpui-kit 1.0.0 (gpui-component 1.0.0), Metal |
| Canvas | 自定义 geometry/document/selection/hit_test |
| Terminal | portable-pty 0.9, alacritty_terminal 0.26, crossbeam-channel |
| Runtime | 纯 Rust 状态机与 LiveNode 注册表 |
| Storage | rusqlite bundled SQLite、recent/settings/canvas/session checkpoint |
| ASR | provider registry、统一事件/管线、Local Sherpa、Cloud Azure、模型安装 |
| Voice input | CoreAudio 采集、重采样、PCM 流、共享 Silero VAD |
| TTS | 内置 Provider 注册表、回复级 PCM 流、本地模型验证；远程协议在 `tts::providers`，Sherpa 适配在 `voice_sherpa` |
| Packaging | cargo-packager, 未签名 `.app` / `.dmg` |

## 4. Where to find

| 问题 | 去哪儿 |
|------|--------|
| 人类快速上手、Phase 路线 | [`README.md`](README.md) |
| 系统拓扑、数据模型、核心流程 | [`ARCHITECTURE.md`](ARCHITECTURE.md) |
| Agent 短导航 | [`AGENTS.md`](AGENTS.md) |
| 展开工程手册、命令、测试规范 | [`CLAUDE.md`](CLAUDE.md) |
| Workspace 依赖、版本 pin | [`Cargo.toml`](Cargo.toml) |
| 打包配置 | [`Packager.toml`](Packager.toml) |
| DMG 构建、签名、公证与产物验收 | [`.agents/skills/release-dmg/SKILL.md`](.agents/skills/release-dmg/SKILL.md)，使用 `release-dmg` |
| 几何/节点/选择/命中/viewport | [`crates/canvas/src/`](crates/canvas/src/) |
| PTY、ANSI grid、按键编码 | [`crates/terminal/src/`](crates/terminal/src/) |
| 焦点、输入路由、LiveNode 生命周期 | [`crates/runtime/src/`](crates/runtime/src/) |
| NormaSession/Rig/AgentCardAdapter seam | [`crates/agent/src/`](crates/agent/src/) |
| ASR provider、识别协议、模型安装与完整性 | [`crates/asr/src/`](crates/asr/src/) |
| 麦克风、PCM 与共享 VAD | [`crates/voice_input/src/`](crates/voice_input/src/) |
| 多 provider ASR 与 Azure 决策 | [`docs/adr/0026-own-built-in-asr-providers-and-azure-speech-in-asr.md`](docs/adr/0026-own-built-in-asr-providers-and-azure-speech-in-asr.md) |
| 日志持久化、轮转与历史清理 | [`docs/adr/0027-persist-and-retain-app-diagnostic-logs.md`](docs/adr/0027-persist-and-retain-app-diagnostic-logs.md) |
| App 故障日志与快速检索 | 当前日志：`~/.norma/logs/norma-os.$(date +%F).log`；实时查看：`tail -f ~/.norma/logs/norma-os.$(date +%F).log`；错误检索：`rg -i "error\|warn\|failed" ~/.norma/logs/norma-os.$(date +%F).log`；`cargo run -p app` 同时查看启动终端 |
| ASR Hotword 加载、扩展与调优 | [`docs/references/asr-hotwords.md`](docs/references/asr-hotwords.md) |
| 通用本地模型安装原语 | [`crates/model_store/src/`](crates/model_store/src/) |
| 按需媒体目录、缓存与下载状态 | [`crates/media_store/src/`](crates/media_store/src/)，网络与 GPUI 适配在 `crates/app/src/media/` |
| TTS Provider、流接口、模型/Voice 与安装验证 | [`crates/tts/src/`](crates/tts/src/) |
| SQLite store、migration、持久化边界 | [`crates/storage/src/`](crates/storage/src/) |
| Workspace 元数据、路径展示 | [`crates/workspace/src/`](crates/workspace/src/) |
| 主题色 | [`crates/ui/src/theme.rs`](crates/ui/src/theme.rs) |
| iOS 原生页面、组件、色彩与动效样式规范 | [`docs/design-docs/norma-ios-style-guide.md`](docs/design-docs/norma-ios-style-guide.md)；[HTML 视觉速览](docs/design-docs/norma-ios-style-guide.html) |
| Norma 大脑（ACP 后台决策、语音汇报） | [`docs/design-docs/2026-10-23-norma-brain-acp.md`](docs/design-docs/2026-10-23-norma-brain-acp.md)；[实施计划](docs/exec-plans/2026-10-23-norma-brain-acp.md)；[历史原型（已归档）](docs/prototypes/archive/norma-brain/README.md) |
| GUI 组件库（优先使用） | [`docs/references/gpui-component.md`](docs/references/gpui-component.md) |
| UI 菜单/按钮 hover、focus、pressed、selected 规范 | [`docs/quality/ui-interaction-feedback.md`](docs/quality/ui-interaction-feedback.md) |
| Google Material 菜单与选择器设计偏好 | [`docs/design-docs/material-menus.md`](docs/design-docs/material-menus.md) |
| GPUI app shell、画布/cards 渲染 | [`crates/app/src/`](crates/app/src/) |
| 源码组织 | [`CLAUDE.md`](CLAUDE.md) §3；展开见 [`docs/references/crate-file-map.md`](docs/references/crate-file-map.md) |
| Crate 文件地图 | [`docs/references/crate-file-map.md`](docs/references/crate-file-map.md) |
| 快捷键与输入路由 | [`docs/references/keyboard-shortcuts.md`](docs/references/keyboard-shortcuts.md) |
| 测试注释与断言规范 | [`docs/quality/test-requirements.md`](docs/quality/test-requirements.md) |
| 真实 App 桌面 E2E | [`docs/quality/desktop-e2e.md`](docs/quality/desktop-e2e.md)；按模块放在 `test/desktop-e2e/Scenarios/<模块>/`；入口 `scripts/desktop-e2e.sh`；模块边界 [`.agents/skills/norma-desktop-e2e/references/modules.md`](.agents/skills/norma-desktop-e2e/references/modules.md) |
| 行为与 E2E 思维导图 / 回归定位 | [`docs/behavior-map/README.md`](docs/behavior-map/README.md)、[`mindmap.html`](docs/behavior-map/mindmap.html)；工具 `scripts/behavior_map.py`；技能 [`.agents/skills/norma-regression-locate/SKILL.md`](.agents/skills/norma-regression-locate/SKILL.md) |
| 文档现行入口与历史状态 | [`docs/README.md`](docs/README.md) |
| 打包与 release | [`docs/references/packaging.md`](docs/references/packaging.md) |
| 卡片 RuntimeEvent 扩展 | [`docs/references/card-runtime-events.md`](docs/references/card-runtime-events.md) |
| 机械化约束（lint 脚本） | [`docs/quality/mechanized-constraints.md`](docs/quality/mechanized-constraints.md) |
| Agent 执行分级与提交完整性 | [`docs/quality/agent-execution-policy.md`](docs/quality/agent-execution-policy.md) |
| 多 worktree 串行共享缓存、临时独立构建、回收与 E2E 边界 | [`docs/references/task-build-cache.md`](docs/references/task-build-cache.md)，入口 `scripts/task-build-cache.py` |
| 历史 SDD 施工记录 | [`.superpowers/sdd/progress.md`](.superpowers/sdd/progress.md) |

## 5. 改完代码必跑的验证

下表针对本次实际新增或修改的行为；仅提交/合并时，按[执行规范](docs/quality/agent-execution-policy.md)复用已有证据并做增量验证。

| 改了 | 跑 |
|------|----|
| `crates/agent/**` | `cargo test -p agent` |
| `crates/canvas/**` | `cargo test -p canvas` |
| `crates/terminal/**` | `cargo test -p terminal` |
| `crates/runtime/**` | `cargo test -p runtime` |
| `crates/storage/**` | `cargo test -p storage` |
| `crates/model_store/**` | `cargo test -p model_store` |
| `crates/media_store/**` | `cargo test -p media_store` |
| `crates/asr/**` | `cargo test -p asr`；真实 Azure L3 按需跑 `cargo test -p asr --test azure_real -- --ignored --nocapture` |
| `crates/voice_input/**` | `cargo test -p voice_input` |
| `crates/tts/**` | `cargo test -p tts` |
| `crates/ui/**` | `cargo test -p ui` |
| `crates/app/**` | `cargo check -p app` |
| 用户流程验收 | 受影响 crate 的单元/集成测试；真实 App 流程检查最终结果，页面/样式优先 desktop-e2e，覆盖不到再降级 Computer Use |
| 跨 crate 行为 | `cargo test --workspace` |
| GPUI/打包相关 | `cargo build -p app --release` |
| 域层依赖边界 | `cargo tree -p canvas -p terminal -p runtime | grep -i gpui` 应无输出 |
| TTS Provider 网络边界 | `bash scripts/check-tts-provider-boundaries.sh` |
| 存储层依赖与热路径边界 | `bash scripts/check-storage-boundaries.sh` |
| 拖拽/关闭/session 扫描性能护栏 | `bash scripts/check-performance-guardrails.sh` |
| 视频壁纸低拷贝护栏 | `python3 scripts/check-video-wallpaper-performance.py` |
| 构建与运行时 SOCKS 代理支持 | `bash scripts/check-socks-proxy-support.sh` |
| 代码行数 lint | `bash scripts/check-max-file-lines.sh` |
| 禁止 `#[allow]` lint | `bash scripts/check-no-allow.sh` |
| Agent 指南行数 lint | `bash scripts/check-agent-guide-lines.sh` |
| Rust 行注释变更 | `python3 scripts/check-comments.py` 检查新增行。逐条判断提示，保留有价值的说明，详见[检查范围](docs/quality/mechanized-constraints.md#rust-comment-checks) |

## 6. 常用命令

```bash
cargo run -p app
python3 scripts/task-build-cache.py shared -- check -p app
python3 scripts/task-build-cache.py gc --apply
cargo test -p canvas -p terminal -p runtime -p storage -p model_store -p tts
cargo test --workspace
cargo check -p app
bash scripts/check-storage-boundaries.sh
bash scripts/check-performance-guardrails.sh
bash scripts/check-tts-provider-boundaries.sh
python3 scripts/check-video-wallpaper-performance.py
bash scripts/check-socks-proxy-support.sh
bash scripts/check-max-file-lines.sh
bash scripts/check-no-allow.sh
bash scripts/check-agent-guide-lines.sh
bash scripts/install-git-hooks.sh
cargo build -p app --release
./scripts/release-local.sh
./scripts/release-local.sh --notarize
RUST_LOG=trace cargo run -p app
```

Metal 工具链检查：

```bash
xcrun metal --version
```

## 7. 给 Agent 的协作约定

- 行动前先检索本地文件，不凭记忆回答。
- **禁止用穷举实现意图识别。** 不得用命令名白名单、关键词表、同义句或正则猜测用户意图。结合上下文理解任务，按用户明确授权、结构化操作和实际作用对象校验权限。新工具无需逐个登记，模型判断不能扩大授权。回归测试要覆盖等价写法和相同工具的越界操作。
- 涉及 GPUI API、元素、样式、actions、async、testing 或 troubleshooting 时，先加载对应 `gpui-*` skill；若 skill 与 `gpui =0.3.0` 或现有代码冲突，以本仓库验证结果为准。
- 修改代码后按第 5 节跑对应验证；验证失败先定位根因。
- 按 [`docs/quality/agent-execution-policy.md`](docs/quality/agent-execution-policy.md) 选择最小充分流程；没有明确理由，不启动重型 skill、并行审查或全仓验证。
- **进行代码 review 时必须使用独立 subagent 做对抗式审查**：主动寻找反例、遗漏和测试假阳性，主 Agent 核验发现及证据；触发条件与范围见 [`docs/quality/agent-execution-policy.md`](docs/quality/agent-execution-policy.md)。
- 新增测试必须遵守第 2 节测试结构规范。
- 处理带验收标准的需求时，先把每条验收标准映射到相应的单元/集成测试或真实 App 验收证据。
- 若新增长期文档，优先建立 `docs/product-specs/`、`docs/design-docs/`、`docs/exec-plans/` 这类 canonical 路径；`.superpowers/sdd/` 只作为历史上下文，除非明确继续旧 SDD 流程。
- 生成截图或图片时，保存为文件并在回复里用 Markdown 图片语法引用绝对路径。

## 8. 添加新规则的原则

新规则应来自真实踩坑。流程：

1. 复盘 Agent 或实现哪里失误。
2. 把短指针写进 `AGENTS.md`，把展开说明写进 `CLAUDE.md` 或 `docs/`。
3. 如果能机械化，补测试、脚本或 CI 约束。
4. 保持 `AGENTS.md` 和 `CLAUDE.md` 的重叠事实一致。
