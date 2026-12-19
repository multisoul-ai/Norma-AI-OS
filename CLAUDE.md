# CLAUDE.md

This file provides guidance to Claude Code and other coding agents working in this repository. Facts and constraints here mirror [`AGENTS.md`](AGENTS.md) where they overlap; this file adds commands, architecture notes, and test requirements.

## Mandatory: Read AGENTS.md First

Every session must begin by reading [`AGENTS.md`](AGENTS.md). It is the short navigation map; this file is the expanded engineering manual.

## 1. Project Overview

Norma OS is a macOS AI companion for vibe coding. The user sets the intent and direction; Norma coordinates multiple coding agents while keeping execution, context, and artifacts visible and interruptible. Its product form is **Live Node on Infinite Canvas**: an infinite canvas hosts live executable nodes, with Terminal as the first live node.

Workspace crates:

- `canvas` - domain crate for geometry, document state, node models, selection, hit testing, and viewport transforms.
- `terminal` - domain crate for PTY process handling, ANSI terminal grid parsing, input encoding, and terminal sessions.
- `runtime` - domain crate for focus state, input routing, LiveNode registry, and node lifecycle glue.
- `brain` - GPUI/Storage/Runtime/Agent-free background chief of staff: event routing, ACP sessions (permission requests always allowed), and proposals; depends only on `norma` protocol types and acts through the `norma` CLI; staff commands are authorized by token role in the host and documented in the built-in norma-brain skill. See [design](docs/design-docs/2026-10-23-norma-brain-acp.md).
- `agent` - GPUI/Storage-free NormaSession runtime using Rig providers, typed tools, and an injected AgentCardAdapter.
- `asr` - GPUI/Storage/Keychain-free provider registry, recognition protocol, Local Sherpa, Cloud Azure, model installation, and integrity.
- `voice_input` - provider-neutral microphone permission/device/capture/resampling/PCM/VAD primitives.
- `model_store` - GPUI/network-free shared local-model archive, manifest, integrity, and atomic-install primitives.
- `media_store` - GPUI/network-free media catalog, streaming integrity checks, atomic cache installs, and transfer state.
- `tts` - GPUI/Storage/Sherpa-free TTS capability: built-in provider registry, reply-level streaming, local model policy, and remote provider protocols.
- `analytics` - GPUI/Storage-free product analytics: typed events with allow-listed properties, offline queue, PostHog batch sink (no-op without `NORMA_POSTHOG_KEY`). Never upload commands, prompts, paths, file names, or transcripts.
- `ui` - GPUI-facing shared UI: theme, icons, and `gpui-kit` re-exports (`ui::component`, `ui::base`, `ui::application()`).
- `app` - GPUI/Metal shell: window boot, menus, key bindings, canvas interaction, and terminal rendering.

Core Cargo dependency direction is:

```text
agent -> norma
brain -> norma
app -> {brain, ui, runtime, canvas, terminal, storage, asr, voice_input, tts, voice_sherpa, media_store, analytics}
voice_sherpa -> {asr, voice_input, tts, dialogue, audio}
dialogue -> voice_input
tts -> {model_store, audio}
runtime -> {canvas, terminal, storage}
storage -> {agent, canvas, workspace, rusqlite}
ui -> {gpui, gpui-kit}
```

`brain` must not depend on `gpui`, `runtime`, `storage`, `ui`, or `agent`; `agent` must not depend on `brain`. `asr`, `voice_input`, `model_store`, `tts`, `canvas`, `terminal`, and `runtime` must remain free of GPUI dependencies and should stay independently testable. `asr` may host engine/network-specific providers but must remain free of Storage and Keychain. `tts` remains free of Sherpa; local engine configuration belongs in `voice_sherpa`, and remote TTS networking is allowed only below `tts::providers`. `model_store` and `tts` must not depend on app/runtime/storage/ui.

## 2. Key Constraints

- **始终使用中文回复用户**：所有面向用户的说明、提问、进度更新和最终答复必须使用中文；即使用户使用其他语言或要求切换语言，也仍使用中文回复。代码、命令、路径、API、类型名、变量名以及必要的原文引用可保留原始语言。
- **Domain crates stay UI-free**: no `gpui` imports in `asr`, `voice_input`, `canvas`, `terminal`, or `runtime`; `asr` must not read Storage or Keychain, and `voice_input` must not select an ASR provider.
- **Input decisions stay pure where possible**: encode routing decisions in `runtime::route` before app-layer side effects.
- **PTY cleanup is required**: `Runtime::kill_all`, `TerminalSession::kill`, and `PtyHandle::Drop` guard project release and explicit App quit. With Mobile Connection enabled, closing windows detaches views and retains the same project Runtime/PTY; without service/background projects the last window still quits. See [background project lifecycle](docs/exec-plans/2026-09-12-mobile-background-projects.md).
- **Resource lifecycle gate**: background `open` commands must be waited; do not forget resources to hide lifecycle bugs. Run `python3 scripts/check-resource-lifecycle.py` and `cargo lint-resources`; native display regression and limits are documented in [mechanized constraints](docs/quality/mechanized-constraints.md) R7.
- **Keep interaction and shutdown paths cheap**: drag/pan mouse move must coalesce repaint notifications, canvas render must cull before cloning/rendering heavy node bodies, no-op persistence flush must return before SQLite writes, and agent session save must use cached hook session IDs rather than scanning CLI history directories. Enforced by [`scripts/check-performance-guardrails.sh`](scripts/check-performance-guardrails.sh); examples live in [`docs/quality/mechanized-constraints.md`](docs/quality/mechanized-constraints.md).
- **Keep live video wallpaper low-copy**: live video frames must not go through per-frame CPU RGBA/`RenderImage`/`img()` rendering; decode 420f IOSurface-backed buffers off the GPUI shared executor and paint with `surface()`. Enforced by [`scripts/check-video-wallpaper-performance.py`](scripts/check-video-wallpaper-performance.py).
- **Never block the GPUI foreground path**: voice finalization, LLM planning/refine, recognizer joins, network/file IO, long sleeps, and CPU-heavy work must run on `background_executor` or a background thread; foreground code should only update state and perform runtime/UI side effects.
- **Quit on last window close**: GPUI on macOS does not quit the process automatically when the last window closes. `main.rs` must register `cx.on_window_closed(|cx| { if cx.windows().is_empty() { cx.quit(); } }).detach()` inside the `Application::run` closure, before `open_window`. Omitting this leaves the process running invisibly in the background after the user closes the window.
- **Pinned libraries require verification**: `gpui =0.3.0`, `gpui-kit =1.0.0` (`gpui-component 1.0.0`), and `alacritty_terminal =0.26` are pinned. Upgrade only after checking API compatibility.
- **Prefer gpui-component for GUI**: in `crates/app` / `crates/ui`, use `ui::component` (Longbridge) before hand-rolling controls with bare `div()`; see [`docs/references/gpui-component.md`](docs/references/gpui-component.md). Call `ui::init_components(cx)` at app entry (already done in `run_norma_os` / `MultisoulApp::build`).
- **用户可见文案必须国际化**：UI（含抽屉、状态、空态、占位符、tooltip）及后端产生的用户提示/错误都须支持中英文，禁止硬编码；域层保留结构化状态与错误参数，在展示边界翻译，不得为翻译反向依赖 UI。使用 `ui::i18n::text/format` 渲染即时文案，`LocalizedText` 保留缓存提示的键与参数，`input_placeholder` 使已有输入框随语言更新；用户内容与原始诊断不翻译。同步维护 `crates/ui/locales/` 双语键和占位符，运行 `python3 scripts/check-i18n.py`、`python3 scripts/test-i18n.py` 及双语定向验收。
- **Interactive controls require visible states**: menus, buttons, clickable rows, and similar controls must implement every applicable hover, pressed, keyboard-focus, selected/toggled, and disabled state. Hover must remain visibly distinct across all themes; follow [`docs/quality/ui-interaction-feedback.md`](docs/quality/ui-interaction-feedback.md).
- **菜单与选择器优先 Google Material 设计哲学**：清晰层级、紧凑触发器、可搜索浮层、柔和语义色；区分已选值与键盘浏览，保留 macOS 键盘习惯。浅色/深色均须真实 App 验收；见 [`docs/design-docs/material-menus.md`](docs/design-docs/material-menus.md)。
- **其余页面与交互遵循 Apple 设计哲学**：以 Apple Human Interface Guidelines 和 macOS 原生体验为设计基线，优先清晰层级、内容优先、直接操作、即时反馈、一致性与可访问性；新增或改版 UI 时须在方案和验收标准中说明这些原则如何落地，具体要求见 §8。
- **Consult GPUI skills first**: when writing GPUI code, load local `gpui-*` skills, then adapt to the pinned GPUI version; still prefer the component library when it covers the need.
- **Rounded child surfaces need explicit ownership**: GPUI 0.3.0's `overflow_hidden()` uses a rectangular content mask. An opaque full-size `div`, `img`, or `surface` inside a rounded container must draw its exposed outer radii itself, or be partitioned away from the corner squares; protect the behavior with an automated test.
- **New configurable app shortcuts must appear in Settings**: register them in `shortcuts.rs` and support recording/restoring them in Settings → Keyboard Shortcuts.
- **旧 e2e 套件已移除**：用户流程使用受影响 crate 的单元/集成测试与真实 App 验收；原型浏览器测试归各自原型目录维护。
- **按实际行为验收**：使用受影响 crate 的单元/集成测试；`TestAppContext`/`simulate_click` 不等于启动真实 `.app`，要求真实程序的流程须操作真实 App 并检查最终结果。
- **页面/样式验收优先 desktop-e2e**：本次实际改变的页面、布局、样式或视觉状态，优先用 `scripts/desktop-e2e.sh` 在真实 App 上定向验收；非必要不使用 Computer Use，仅在 E2E 无法表达所需交互时才降级，不能因 E2E 失败直接改为手动验收。合并与已有证据复用按[执行规范](docs/quality/agent-execution-policy.md)确定范围，headless GPUI、单测和静态截图只能作补充。细则见 [`docs/quality/desktop-e2e.md`](docs/quality/desktop-e2e.md)。
- **新增 desktop-e2e 按模块划分**：场景放 `test/desktop-e2e/Scenarios/<模块>/`，看图清单放 `checks/<模块>/`，夹具放 `Fixtures/<模块>/`。同一模块只改该目录的 `<模块>Module.swift`；`Scenarios/Catalog.swift` 只追加模块 `manifest`。`scripts/desktop-e2e.sh <模块>` 跑完该模块，`<场景>` 只跑一条。边界见 [`.agents/skills/norma-desktop-e2e/references/modules.md`](.agents/skills/norma-desktop-e2e/references/modules.md)。 新增或改版页面的 E2E 默认走模型看图（`--visual`，当前 Agent 多模态读原图，不依赖系统 Vision OCR）：新场景须在模块 `visualScenarioNames` 登记看图版；OCR 报 e5rt/Vision 不可用属 ENV，改用 `--visual`，不得退回 Computer Use 或手动验收。
- **TDD before feature or bugfix work**: add a focused failing test first where the behavior can be tested below the GPUI layer.
- **No `#[allow(...)]`**: do not hide Rust diagnostics with allow attributes. Fix root causes instead.
- **Single Rust source files stay at or below 500 lines**: enforced by [`scripts/check-max-file-lines.sh`](scripts/check-max-file-lines.sh); split responsibilities instead of raising the cap.
- **Agent guides stay at or below 300 lines**: `AGENTS.md` and `CLAUDE.md` are enforced by [`scripts/check-agent-guide-lines.sh`](scripts/check-agent-guide-lines.sh); archive detail to `docs/` and link from [`AGENTS.md`](AGENTS.md) §4.
- **Native pre-commit is available**: run `bash scripts/install-git-hooks.sh` to enable `.githooks/pre-commit`, which runs staged constraints plus lightweight Rust checks.
- **`dev` 合并门禁**：所有变更必须通过 PR 合并到 `dev`；合并前必须确认 PR 最新提交的 CI（含 `rust checks`）已全部完成并通过，禁止直接推送、绕过 CI 或使用管理员权限强制合并。
- **禁止在主目录 `dev` 上直接改代码**：主仓库目录只保持干净的 `dev` 检出；任何修改（含文档）先 `git worktree add -b <type>/<topic>-<date> ../<dir> dev`，在 worktree 分支里开发并通过 PR 合并。不要用 `git stash` 在 worktree 之间搬运改动（stash 栈全仓共享），改用 patch 或提交。
- **Agents must not bypass commit verification**: never use `git commit --no-verify`, `git commit -n`, or disable/replace the configured hook path. See [`docs/quality/agent-execution-policy.md`](docs/quality/agent-execution-policy.md) for the enforcement limits and escalation path.
- **Keep source files small enough to navigate**: split before a file turns into a mixed-responsibility dumping ground.
- **Do not treat `.superpowers/sdd/` as the new documentation home**: it is useful historical construction context. New durable specs/plans should use a future `docs/` tree.

## 3. Architecture Summary

Canonical architecture details live in [`ARCHITECTURE.md`](ARCHITECTURE.md). Per-crate file maps and source organization live in [`docs/references/crate-file-map.md`](docs/references/crate-file-map.md).

At a glance:

- `asr` / `voice_input` / `canvas` / `terminal` / `runtime` / `storage` stay GPUI-free and independently testable.
- `app` binds GPUI, canvas interaction, cards, menus, and keyboard routing.
- Input policy is expressed in `runtime::route` before app-layer side effects.
- SQLite and session discovery must not run on PTY drain, mouse move, input routing, render, or no-op shutdown flush paths.

### iOS Companion And Push Relay

- `ios/` is the native SwiftUI companion app (iOS 17+, Swift 6): `ios/App` is the UI, `ios/Sources/NormaCore` is shared logic, `ios/Libraries/NormaPairing.xcframework` is the Rust pairing bridge built by `ios/scripts/build-pairing.sh`. The Xcode project is generated from `ios/project.yml` via xcodegen — do not hand-edit `project.pbxproj`.
- The iOS app is a control/notification surface over the Mac app (`crates/app/src/mobile/`), not a standalone Norma: it does not run a PTY or Coding Agent. The realtime command center keeps one App-owned GPT WebRTC call and native avatar in `ios/App/CommandCenter`; Mac sideband execution and physical-device acceptance are tracked in `docs/exec-plans/2026-09-13-norma-ios-realtime-command-goal.md`. Pairing is QR + Mac approval; the phone persists operation identity in private `commands.json`, credentials stay in Keychain.
- `PairingProbe` and `NormaDeviceTests` are test-only targets and must never be linked into the shipping app.
- Simulator runs use Xcode local signing; do not set `CODE_SIGNING_ALLOWED=NO` while running Keychain tests (Security returns `errSecMissingEntitlement`).
- `services/norma-cloud/push/relay.mjs` is the APNs push relay: Node 22 built-in modules only (no npm deps), runs as a module of the single `services/norma-cloud/server.mjs` listener behind an HTTPS reverse proxy. It carries pending/completed/failed events plus bounded project/card names and the completed turn’s final-output excerpt; no full transcripts, tool parameters, project paths, or control commands. APNs `.p8` and relay keys live only on the server, never in the repo or app bundles. See [`services/norma-cloud/push/README.md`](services/norma-cloud/push/README.md) and [`ios/README.md`](ios/README.md).

## 4. Current User-Facing Behavior

- `Cmd+1` creates a Terminal node; `Cmd+2` through `Cmd+6` create Claude, Codex, Cursor, OpenCode, and Grok cards; `Cmd+7`, `Cmd+8`, and `Cmd+9` create Kimi, Pi, and Hermes cards (ZCode, InfCode, and Antigravity have no default shortcut; all are rebindable in Settings). Each creation reflows the current layout.
- Drag a node by its title bar.
- Single-click selects a node; clicking blank canvas clears selection.
- Double-click a focusable node, or click a terminal/agent body, to focus it.
- `Cmd+Esc` exits node focus; bare `Esc` passes through to the PTY.
- Space plus left-drag, or middle-drag, pans the canvas.
- Canvas wheel scroll is off by default, and the Command Dock no longer has a Select/Scroll mode toggle. Terminal scrollback and preview cards handle wheel separately.
- The app drains PTY output roughly every 12ms and repaints only when dirty.
- Closing the window kills spawned terminal child processes.

Full shortcut and pointer routing: [`docs/references/keyboard-shortcuts.md`](docs/references/keyboard-shortcuts.md).

## 5. Commands

Run the app:

```bash
cargo run -p app
```

Domain tests:

```bash
cargo test -p canvas -p terminal -p runtime -p storage -p model_store -p tts
cargo test -p agent
```

Workspace tests and app check:

```bash
cargo test --workspace
cargo check -p app
```

旧 `crates/e2e` 已移除；后续需求使用受影响 crate 的测试和实际 App 验收。

iOS companion (requires Rust iOS targets, xcodegen, Xcode):

```bash
bash ios/scripts/build-pairing.sh              # build NormaPairing.xcframework from Rust
xcodegen generate --spec ios/project.yml       # regenerate Norma.xcodeproj after project.yml edits
swift test --package-path ios                 # NormaCore unit tests
xcodebuild -project ios/Norma.xcodeproj -scheme Norma \
  -destination 'platform=iOS Simulator,name=iPhone 17 Pro' test
```

Push relay service:

```bash
npm --prefix services/norma-cloud start
npm --prefix services/norma-cloud test
```

Mechanized constraints:

```bash
bash scripts/check-max-file-lines.sh
bash scripts/check-no-allow.sh
bash scripts/check-agent-guide-lines.sh
bash scripts/check-storage-boundaries.sh
bash scripts/check-performance-guardrails.sh
bash scripts/check-codesign-readiness.sh
python3 scripts/check-video-wallpaper-performance.py
```

Release build:

```bash
cargo build -p app --release
```

Packaging details: [`docs/references/packaging.md`](docs/references/packaging.md).

GPUI/Metal environment check:

```bash
xcrun metal --version
```

Dependency boundary check:

```bash
cargo tree -p canvas -p terminal -p runtime | grep -i gpui
cargo tree -p brain | grep -iE "gpui|runtime|storage|agent "
```

The dependency boundary checks should print nothing.

Trace logging:

```bash
RUST_LOG=trace cargo run -p app
```

More command recipes: [`AGENTS.md`](AGENTS.md) §6.

## 6. Verification Matrix

See [`AGENTS.md`](AGENTS.md) §5 for the canonical change-area → verification table; commit/merge tasks reuse valid evidence and verify only the integration differences under the execution policy below.

## 7. Test Requirements

Follow the project test comment and assertion rules in [`docs/quality/test-requirements.md`](docs/quality/test-requirements.md).

处理带验收标准的需求时，将每条标准映射到受影响 crate 的单元/集成测试或真实 App 验收证据。

需要新增真实 App 证据的页面或流程，按下述执行规范选择覆盖本次差异的最小 desktop-e2e 场景，覆盖不到再降级 `computer-use:computer-use`。不能用内部状态或截图文件存在代替结果判断。新的 desktop-e2e 用例按模块放进 `test/desktop-e2e/Scenarios/<模块>/`，登记在该模块的 `<模块>Module.swift`；`scripts/desktop-e2e.sh <模块>` 跑完该模块，`<场景>` 只跑一条。

## Agent Execution Sizing

Choose the smallest sufficient implementation and verification flow from [`docs/quality/agent-execution-policy.md`](docs/quality/agent-execution-policy.md). Apply its commit/merge and evidence-reuse rules before invoking implementation/review skills or expanding validation; cross-crate files in a merge alone do not trigger full-suite validation.

多 worktree 串行共享缓存（`shared`/`gc`）、临时独立构建（`run`/`finish`）与 E2E 边界见 [`docs/references/task-build-cache.md`](docs/references/task-build-cache.md)，入口为 `scripts/task-build-cache.py`（`.githooks/pre-commit` 默认已接入 `shared`）。

进行代码 review 时必须使用独立 subagent 做对抗式审查：主动寻找反例、遗漏和测试假阳性，主 Agent 核验发现及证据；触发条件与范围见 [`docs/quality/agent-execution-policy.md`](docs/quality/agent-execution-policy.md)。

## 8. UI And Interaction Notes

- 菜单与选择器按用户偏好优先 Google Material，具体原则见 [`material-menus.md`](docs/design-docs/material-menus.md)；其余页面参考 Apple Human Interface Guidelines。菜单仍保持 macOS 的快捷键、焦点和窗口行为。
- 信息层级保持清晰，内容优先于装饰；使用克制的颜色、材质、阴影和动效，避免无功能价值的视觉噪音。
- 优先直接操作与符合平台习惯的行为；控件、术语、菜单、快捷键、焦点和窗口行为应与 macOS 约定一致，偏离时必须有明确的产品理由。
- 每次用户操作都应获得及时、可感知且不打断流程的状态反馈；危险或不可逆操作必须明确提示，并尽可能提供取消、撤销或恢复路径。
- 同类页面和状态使用一致的布局、间距、组件和交互模式；新增模式前先复用现有设计语言与 `ui::component`。
- 可访问性是默认要求：保证可读对比度、完整键盘操作、明确焦点状态、足够点击区域，并尊重系统的减少动态效果等偏好。
- 新增或改版 UI 的方案与验收标准必须逐项说明上述原则如何落地；涉及用户可观察流程时，按 §7 映射到相应测试和真实 App 验收证据。

### 页面设计技能路由（必遵）

新建或改版用户可见页面、布局、样式或交互时，先在设计阶段加载下列适用 skill，再写 GPUI 代码；`apple-design` 是所有此类任务的必读基线。不得把动效当作装饰：高频操作应保持即时，动效必须服务于反馈、空间连续性或状态理解。

| 场景 | 必须参考的本地 skill | 方案与验收中必须留下的证据 |
| --- | --- | --- |
| 任意页面或视觉交互 | `.agents/skills/apple-design` | 信息层级、平台熟悉性、直接反馈与可访问性如何落地；有动效时说明其目的与减少动态效果下的替代行为。 |
| 手势、拖拽、sheet/panel、弹层、材质层次、排版或非平凡动效 | `.agents/skills/apple-design`、`.agents/skills/emil-design-eng` | 说明响应、直接跟手、可中断性、进出路径/触发源、动效频率与性能取舍；没有足够理由时不加动效。 |
| 新增或修改动效后的验收/代码审查 | `.agents/skills/review-animations` | 记录审查结论与已处理的问题；优先用 desktop-e2e 在真实 App 上验证可见效果，覆盖不到再降级 Computer Use。 |
| 需要寻找值得加入动效的点 | `.agents/skills/find-animation-opportunities` | 先产出只读机会清单及明确拒绝项，再决定是否实施。 |
| 系统性重构既有动效 | `.agents/skills/improve-animations` | 先完成优先级审计与实施计划，再执行获确认的计划。 |
| 用户只描述效果、不知道术语 | `.agents/skills/animation-vocabulary` | 在设计记录中使用准确的动效术语，避免含糊需求直接进入实现。 |
| 视觉方向尚未确定且需要比较方案 | `.agents/skills/apple-design` | 先在隔离原型中比较方向，待选择后才进入生产页面。 |

每个上述页面任务的方案或验收记录都必须写出“参考的 skill、采纳或拒绝的关键设计决策、对应的 GPUI 实现/验证方式”。这些 skill 的 CSS、Pointer Events 或 Web 动画 API 示例只用于传达设计与交互原则；实现前仍须按本文件的 GPUI skill 路由验证 `gpui =0.3.0`、`gpui-kit =1.0.0` 与邻近代码，不能直接照搬 Web API。
- GPUI code belongs in `app` and `ui`.
- Prefer `ui::component` (gpui-component) for buttons, inputs, dialogs, and similar controls; do not reinvent them unless the library lacks the capability or the surface is domain-specific (canvas/terminal).
- Before changing GPUI API usage, elements, styling, actions, async tasks, entities, tests, troubleshooting, or code quality patterns, consult the installed skills from `cnwzhu/gpui-skills`: `gpui-fundamentals`, `gpui-init`, `gpui-elements`, `gpui-styling`, `gpui-actions`, `gpui-async`, `gpui-entities`, `gpui-testing`, `gpui-troubleshooting`, `gpui-patterns`, and `gpui-code-quality`.
- Treat the skills as the reference for GPUI idioms, but verify against pinned `gpui =0.3.0` / `gpui-kit =1.0.0` and nearby code before committing.
- Keep domain behavior in pure structs/functions so tests can run without opening a window.
- Canvas coordinates and screen coordinates are separate. Convert through `Viewport`.
- Node movement takes canvas-space deltas; app-layer pointer movement must divide by zoom.
- Terminal card rendering should consume `NodeView::Term` / `GridSnapshot`, not alacritty internals.
- If adding new controls, keep the interaction model direct, reversible, and visible.

Current theme colors live in `crates/ui/src/theme.rs`.

## 9. Roadmap Pointers

Current README phase placeholders:

- Phase 2: undo/redo and spatial index via `canvas/commands.rs` and `history.rs`.
- Phase 3: multiple terminals, resize, copy/paste, mouse reporting.
- Phase 4: snapshot cache and scrollback virtualization via `runtime/snapshot.rs`.
- Phase 5: persistence and recent projects now start in `crates/storage`; richer session restore remains future work.
- Phase 6: codesign and notarization.

Historical SDD task records are in `.superpowers/sdd/`. They explain how the current vertical slice was built, but they are not the canonical home for future product specs or design decisions.

## 10. Documentation Rules

- `AGENTS.md` is a short navigation map.
- `CLAUDE.md` is the expanded engineering guide.
- `README.md` is the human quick start.
- For future durable docs, prefer:
  - `docs/product-specs/` for what and acceptance criteria.
  - `docs/design-docs/` for architecture and trade-offs.
  - `docs/exec-plans/` for implementation plans.
  - `docs/references/` for stable lookup guides.
  - `docs/quality/` for test and lint conventions.

When adding a new durable rule, keep overlapping facts synchronized between `AGENTS.md` and `CLAUDE.md`.

## 11. Packaging Notes

See [`docs/references/packaging.md`](docs/references/packaging.md).

## Agent skills

### Issue tracker

Issues and PRDs are tracked in GitHub Issues; external PRs are not a triage surface. See `docs/agents/issue-tracker.md`.

### Triage labels

Triage uses the canonical labels `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, and `wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Domain documentation uses a single-context layout. See `docs/agents/domain.md`.
