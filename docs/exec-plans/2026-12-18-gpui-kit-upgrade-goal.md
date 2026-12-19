# Goal：升级至 GPUI Kit 1.0.0（GPUI 0.3.0）并完成回归验收

- **版本**：`v4.1`（2026-12-18，已正式落盘至独立 worktree `chore/rust-toolchain-20261218`）
- **状态**：已创建独立 worktree 并核对基线，**暂停等待用户批准下载安装 Rust `1.100.1`（及 crates.io 新依赖）**；未安装软件、未改系统设置、未推送、未触碰主目录 `dev` 或其他 Agent 的 worktree
- **基线**：本地 `dev@7b331e5a`（比 `origin/dev@f2ffe22b` 超前 1 个未推送 commit `chore: 精简重复和过时注释，保留设计约束与测试依据`，676 文件；若推送 PR 前 `origin/dev` 尚未合入 `7b331e5a`，须先协调或 rebase）
- **执行分级**（依 [agent-execution-policy.md](../../docs/quality/agent-execution-policy.md)）：**第三级（跨 crate 基础设施 / 发布边界变更）**——须具备完整验收矩阵、独立对抗式审查与发布检查；遵守 15 分钟阻塞上报规则与禁止 `--no-verify`
- **落盘位置**：`docs/exec-plans/2026-12-18-gpui-kit-upgrade-goal.md`（独立 worktree `/Users/openclawd/Documents/code/norma-os/norma-rust-1-100`，分支 `chore/rust-toolchain-20261218`）
- **已锁定目标依赖**：`gpui = "=0.3.0"` + `gpui-kit = { version = "1.0.0", default-features = false, features = ["gpui-pre", "component"] }`（Apache-2.0 代码许可，官方 `gpui 0.3.0` 后端，接受 `runtime_shaders` 并在 Phase 3 实测冷启动；暂不切 `gpui-fast`）
- **已锁定工具链与系统基线**：Rust `1.100.1`（含 `rustfmt`、`clippy`）；Xcode `MetalToolchain` 已在本机就绪（`Apple metal version 32023.928`）；macOS 最低版本继续保留 `12.0`
- **当前 vendor 现状（Phase 0 crates.io 原包全量 diff 已完成，零额外隐藏文件）**：
  - `vendor/gpui-0.2.2`（[NORMA_PATCH.md](../../vendor/gpui-0.2.2/NORMA_PATCH.md)）：24 条目（`35d98cd2` 的 `dirty: true` **未夹带**其他隐藏文件）；`src+build` `+1155/-127`、`tests` `+882/-0`、`NORMA_PATCH.md` `+165/-0`。
  - `vendor/gpui-component-0.5.1`（[NORMA_PATCH.md](../../vendor/gpui-component-0.5.1/NORMA_PATCH.md)）：5 条目（`.cargo-ok`、`NORMA_PATCH.md`、`src/text/{inline,node,text_view}.rs`），`+181/-419` 行。

---

## 0. 交叉审核与 Phase 0 实证结论（已完成）

### 0.1 已完成的工作（2026-12-18，零软件安装）
1. **交叉审核与独立对抗式审查（v1 → v2）**：共修正 8 项 P0、6 项 P1、5 项 P2（含 `InputState` 三拆分、`Locale::apply()` 双写 `rust-i18n`、`MetalToolchain` 与 `pre-commit` 硬阻塞、`cargo build -p app -p norma`、`--visual` 同步阻塞协议、权限例外、`settings-space-wallpapers` 假阳性、`35/34 GiB` 磁盘余量、隐藏脚本绑定、`NORMA_E2E_INPUT=ns` 纠偏、`CVPixelBuffer` 5 文件、5 个可选 features、移除 0 命中的 `Colorize::mix`）。
2. **Phase 0 静态源码实证（v2 → v3，临时 `.crate` 源码包已读完清理）**：
   - `vendor/gpui-0.2.2` 12 项中 **8 项已上游化或可直接删除**（§4.1）；**`gpui_platform_macos 0.3.0` 无需任何 patch**。
   - `vendor/gpui-component-0.5.1` **6/6 补丁均可由上游替代**（§4.2），整体删除可行。
   - `macOS 12.0` 兼容实证：`gpui_platform_apple-0.3.0/build.rs:171` 为 `-mmacosx-version-min=12.0`（iOS 才是 15.0）；`gpui_platform_macos-0.3.0` 为 macOS 14+ 用 `CADisplayLink`、12–13 保留共享 `CVDisplayLink` 注册表。
   - `ThemeColor` 22/22 字段、`Theme::change`/`global_mut`、`IconName::path()`（`icons/{stem}.svg`）、`TextView` 图片链接（`linked_image`）全部保留。
   - [.cargo/config.toml](../../.cargo/config.toml) 无 dylint；`check-max-file-lines.sh` 与 `check-no-allow.sh` 不扫描 `vendor/`；仅 `app`/`ui` 直接依赖 `gpui`；本机已装 `opencode v2.3.2` 与 `magick`。
3. **现行基线自动验证 24/24 PASS（在 `dev@f2ffe22b` 只读执行）**：
   - 静态护栏 12/12：`max-file-lines`、`no-allow`、`agent-guide-lines`、`video-wallpaper`、`resource-lifecycle`、`test-resource-lifecycle`（9 tests）、`socks-proxy`、`domain-contracts`、`staff-list-type`、`i18n`（2413 双语键）、`storage-boundaries`、`perf-guardrails`。
   - 契约与生命周期脚本 12/12：`test-agent-guide-lines`、`test-domain-contracts`（2 tests）、`test-socks-portability`、`test-staff-list-type`、`test-release-workflow`、`test-release-info-plist`、`test-release-features`（1 test）、`test-packager-config`、`test-macos-dev-app-runner`、`test-display-link-lifecycle`（`CVDisplayLink=1, dispatch_source_t=8, NSMachPort=1` 前后一致）、`domain-zero-gpui`、`test-i18n`（6 tests）。
4. **`v4` 新增核实**：
   - `settings-a1-runtime-download` **不执行真实下载**（仅断言 `models/a1/engine-downloads` 不存在并核对文案），已从 45 分钟下载例外中移出；真正 45 分钟下载的是 `settings-voice-a1-install`（`2700s` deadline）。
   - `settings-agents-library` 仅打开编辑抽屉截图，**未向 `WorkflowDescription` 键入多行文本**；`content-tab-controls` 已覆盖搜索/过滤；`content-workbench` 已覆盖文件编辑、保存、Git diff、Markdown/HTML/图片/视频预览。

### 0.2 `InputState` 精确迁移清单与 `IconName` 既有缺口
- **`InputState` 精确改造（全仓 47 生产文件，仅 6 组需改，其余保持单行 `InputState`）**：
  1. `EditorState`（1 组）：[workbench/editor.rs](../../crates/app/src/workspace/desktop/drawers/content/workbench/editor.rs#L16)（2 处 `code_editor("text")`：草稿与只读）+ `workbench.rs`、`document.rs`、`controller.rs`。
  2. `TextareaState` 自动增高（1 处）：[staff/composer.rs](../../crates/app/src/app/staff/composer.rs#L16)（`auto_grow(1, 5)`）+ `staff.rs`。
  3. `TextareaState` 多行（3 处）：[preview/editing_actions.rs](../../crates/app/src/preview/editing_actions.rs#L95)（+ `editing.rs`、`cards/preview/editor.rs`）、[settings/norma/mod.rs](../../crates/app/src/settings/norma/mod.rs#L122)（第 129 行同构数组需拆开 subscribe，+ `view.rs`）、[settings/norma/persona/mod.rs](../../crates/app/src/settings/norma/persona/mod.rs#L60)。
  4. 运行时条件混合（1 处）：[settings/agents/text_input.rs](../../crates/app/src/settings/agents/text_input.rs#L127-L131)（`Name` 单行 vs `WorkflowDescription` 多行，改用枚举或 `AnyInputState`）。
  5. 仅删 `.multi_line(false)`（3 文件 4 处）：`cards/agent/queue/form.rs:57`、`settings/voice/view/tts_catalog/reference.rs:270`、`workspace/clone_project/controller.rs:79, 88`。
  6. 共享 helper（1 处）：[crates/ui/src/i18n.rs](../../crates/ui/src/i18n.rs#L28-L38) `input_placeholder`（被 26 文件调用），泛化为 `InputBaseState<M: InputModeKind>`（`gpui-base::input` 已导出）。
- **`IconName` 既有缺口**：全仓 29 个变体、**0 处** exhaustive `match`（`#[non_exhaustive]` 零编译报错）；但 **7 个变体在当前 `dev` 已缺失 SVG**：`ChevronLeft`（`image_viewer.rs`）、`CircleCheck`（`settings/effects/*`）、`EyeOff`（`voice_glow_section.rs`）、`Minus`（`reply/process.rs`、`image_viewer.rs`）、`Redo2`（`reply/actions.rs`、`settings/effects/*`）、`Replace`（`effects/grid.rs`）、`User`（`island/running.rs`）。（`Settings2` 的 `icons/settings-2.svg` 已存在。）**这 7 个不计入本次升级回归**。

---

## 1. 目标、边界与现有功能回归覆盖总矩阵

### 1.1 目标与边界
- **核心原则**：**升级不能改坏任何现有功能**；保留 `ui::component` 门面与 `gpui::*` 导入，只对实际验证通过的范围声明通过，所有未覆盖点必须显式标注。
- **In Scope**：Rust `1.100.1` 升级、`gpui =0.3.0` + `gpui-kit =1.0.0`（facade）接入、上述 6 组 `InputState` 迁移、`Locale::apply()` 双写、5 文件 `CVPixelBuffer` 迁移、最小化 `vendor/gpui-0.3.0` + `vendor/gpui_platform_apple-0.3.0` 补丁、删除 `vendor/gpui-0.2.2` 与 `vendor/gpui-component-0.5.1`、隐藏脚本与 hook 同步、40 条必跑 E2E + 静态护栏 + 单测 + Release 门禁 + 独立对抗式审查、提交面向 `dev` 的 PR（**不自动合并**）。
- **Out of Scope**：不切 `gpui-fast`；不全仓把 `gpui::*` 改名为 `gpui_kit::*`；不用 `gpui_kit::driver` 替换 `e2e_control`；不开启 `gpui-shell`、`gpui-webview`、`speech`、`tree-sitter-languages`、`gpui-kit-assets/bundled`；不做签名/公证发布与自动合并。
- **额外行为变化与 UI 约束核查点**（来自 `gpui-kit 1.0` 发布说明与 [AGENTS.md](../../AGENTS.md) §2）：
  1. 焦点切换（Tab/方向键/Home/End/PgUp/PgDn）自动滚动且无 opt-out——检查设置页、任务侧栏、画布卡片有无意外跳滚；
  2. 单行输入粘贴多行换行转为空格——检查命令 Dock、搜索框、许可证输入、克隆弹窗；
  3. 只读/禁用输入清空 undo 历史；
  4. `TextView` 行内图片默认基线对齐；
  5. Tooltip 按下任意鼠标键即关；
  6. 圆角容器子层不可只靠 `overflow_hidden()`（全尺寸不透明子层须自身圆角）；
  7. 按钮/菜单/列表行 hover/pressed/focus/selected/disabled 反馈在全部现行主题（`ThemeId::ALL`，已下线浅色，以墨黑/蓝宝石之夜等深色为主）下清晰可辨。

### 1.2 现有功能回归覆盖总矩阵（16 个功能域）

| # | 现有功能域 | 升级影响 | 护栏 / 单元 / 集成测试 | 必跑 E2E（精确名） | 核心验收标准 | 不足 / 盲区与兜底 |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | 启动、开机动效与窗口生命周期 | `Application::new` 迁 `gpui_kit::application()`；`CADisplayLink`/`CVDisplayLink`；`runtime_shaders` | `test-macos-dev-app-runner.sh`、`test-display-link-lifecycle.py`、`check-resource-lifecycle.py`、`native_input_focus` | `boot-sync-animation`、`brain-return` | 正常启窗、文字渲染正常（`font-kit`）、无资源泄漏、失焦/回来触发正常；冷启动耗时有实测记录 | 手机服务开启后无窗保活 + Dock 重开复用 PTY 无真实 E2E（依赖单测与人工复核） |
| 2 | 工作空间 CRUD、搜索、重命名、删除与目录保留 | `InputState`、菜单、对话框、`Root`、单行粘贴空格化 | `cargo test -p app`（workspace/dialog） | `workspace-lifecycle`（含 `--repeat 5`）、`workspace-home-design`、`workspace-handoff-effects` | 列表/搜索/重命名/取消与确认删除/SQLite 一致、`keep-me.txt` 保留、重启不恢复 | 无 `workspace-agent-unique-names`（列为 Tier 1B 触发） |
| 3 | 工作区总览与 `scene()` 缩放/切换 | **高**：`scene()` + `scene_transform*` 移植到 `gpui 0.3.0` | `vendor/gpui-0.3.0` `scene_` 单测（含 `debug_bounds_records` 变换） | `workspace-home-preview`、`workspace-switch-shortcuts` | 总览缩略场景渲染、命中、滚轮与快捷键切换无错位/裁剪异常 | 跨多显示器热拔插与释放后极端帧率未由 E2E 覆盖 |
| 4 | 画布布局、删卡补位、嵌套终端分屏 | `gpui 0.3.0` 布局/事件/终端绘制 | `cargo test -p canvas`（若触及）、`domain-zero-gpui` | `canvas-presentation-layout --visual`（含 `--repeat 3`）、`canvas-card-panes --visual`、`canvas-delete-reflow` | 分屏/嵌套输入/折行/删卡补位/CLI Present/重排重启恢复均正常 | `canvas-drawers`、`canvas-run-effects` 列入 Tier 1B/未跑 |
| 5 | 命令 Dock 与快捷指令过滤 | `InputState`、`cleanable`、`/` 过滤 | `app` Dock 单测 | `canvas-command-dock` | 输入 `/` 平铺分组、裸词过滤、回车执行与清空正常 | 无 |
| 6 | 右侧内容抽屉、标签管理与标签搜索 | `tab_search`（`IndentInline`/`OutdentInline`）、`Input`、`Button` | `app` drawer 单测 | `content-tab-controls --visual`、`content-terminal-path-link` | 24 标签切换/搜索过滤、终端路径点击打开右抽屉、SQLite 一致 | `content-tab-controls-close --visual` 列入 Tier 1B |
| 7 | 文件工作台源码编辑与只读查看 | **高**：`workbench/editor.rs` 迁 `EditorState` / `Editor::new` | `app` workbench 单测 | `content-workbench` | 只读选区复制、切换编辑、修改保存、Git diff 与提交均正常 | 未覆盖超大文件（>10k 行）性能压测 |
| 8 | 内嵌浏览器与媒体预览 | **高**：`on_scene_presentation`、`raw_window_handle`（7 处）、`cef_process_tests` | `browser_scene` 单测、`cef_process_tests`、`cargo check --features chromium-browser` | `content-webview-spike`、`NORMA_E2E_INPUT=ns content-video-spike`、`content-external-video --visual`、`content-workbench` | WebView 点击/输入/会话保留/前进后退、MP4 播放时钟推进、图片/Markdown/HTML 预览正常 | 默认测 Wry；CEF（`chromium-browser`）仅编译检查，无真实窗口 E2E |
| 9 | 幕僚模式三栏与 `TextView` 富文本 | **高**：删除 `vendor/gpui-component-0.5.1`，迁 `on_link_click`、`selectable_text`、原生表格折行与流式 | `staff_markdown_text_recovers_intrinsic_size`、`app::staff::` 单测、`check-staff-list-type.py` | `staff-chat-stop-copy --visual`（含 `--repeat 3`）、`staff-chat-stop-copy-en --visual`、`staff-rich-link --visual`、`staff-long-reply --visual`、`staff-workspace-streaming --visual`、`staff-workflow --visual`、`staff-archive --visual`、`staff-withdraw-new --visual` | 流式回复与停止、跨行拖选 Cmd+C/V（Markdown + 纯文本 `plain`）、链接/图片链接进右抽屉、表格长路径折行不裁切、非滚动不与下文重叠、双语/全屏/归档/撤回均正常 | `staff-task-list-layout` 列入 Tier 1B；`staff-withdraw-reuse` 归入长尾未跑；`staff-auto-dispatch` 等 3 条依赖本机凭据目录未进必跑 |
| 10 | 幕僚输入框与图片芯片 | **高**：`staff/composer.rs` 迁 `TextareaState`（`auto_grow(1, 5)`），`Enter`/`Paste` action 捕获 | `embedded_assets_tests`、`app::staff::` 单测 | `staff-composer-images --visual`、`staff-workflow --visual` | 1–5 行自动增高、Enter 发送 / Shift+Enter 换行、粘贴图片芯片显示与移除正常 | 无 |
| 11 | 预览卡片编辑 & 记忆/人格多行输入 | **高**：3 处迁 `TextareaState`（含 `norma/mod.rs:129` 拆 subscribe） | **Phase 2A 必须新增聚焦单测**（输入/换行/保存/dirty/placeholder 切语言） | **无现成 E2E** | 单测验证多行输入、软换行、dirty 状态与 `input_placeholder` 随语言切换 | **现行 E2E 缺口**：需人工抽查打开预览编辑、Norma 记忆与人格页 |
| 12 | 设置页：主题、键盘、快捷键、Agent 编辑抽屉 | **高**：`sync_component_theme`、`settings/agents/text_input.rs` 混合单/多行、焦点自动滚动、菜单/Switch/Radio/Select | `cargo test -p ui`（6 主题 WCAG 4.5:1 与 hover/pressed ≥9/255）、**新增 `text_input.rs` 聚焦单测** | `settings-theme-consistency --visual`、`settings-space-wallpapers`（静态 PNG）、`settings-responsive-keyboard`、`settings-agents-library`、`settings-shortcut-customize` | 6 主题一致、hover/pressed 清晰、键盘导航无异常跳滚、快捷键录制生效、Agent 抽屉正常展开 | `settings-agents-library` **未键入** `WorkflowDescription` 多行文本（靠新增单测+人工抽查）；`settings-space-wallpapers` **仅测静态 PNG** |
| 13 | 国际化双语实时切换 | **高**：`Locale::apply()` 显式双写 `rust-i18n 3.1.5` 与 `gpui-kit`（`4.2.0`）；`input_placeholder` 泛化 | `check-i18n.py`、`test-i18n.py`、**新增 `Locale::apply()` 双语切换单测（先红后绿）** | `settings-basic-preferences`、`settings-live-i18n --visual`、`staff-chat-stop-copy-en --visual` | 运行时切换中/英文立即生效，缓存文案与既有输入框 placeholder 同步更新，不残留 `en` | 无 |
| 14 | 视频壁纸与 Ego 实时预览 | **高**：`CVPixelBuffer` 5 文件迁 `objc2-core-video =0.3.2`；`SurfaceBounds.opacity` 迁 `gpui_platform_apple` | `check-video-wallpaper-performance.py`、`video_decoder_tests`、`cargo check --features e2e-test-support`、`l3-test-support` | 间接：`boot-sync-animation`、`content-video-spike`（**无直接视频壁纸/Ego 预览 E2E**） | 420f 零拷贝校验通过（不退回 CPU RGBA）、IOSurface 无泄漏、`opacity` 正常生效 | **现行 E2E 缺口**：需人工目视确认视频壁纸与 Ego 实时预览（或见 §8.2 问题 3 是否新增 1 条 E2E） |
| 15 | 灵动岛窗口、队列与系统热键 | `display_id`、`raw_window_handle`、macOS 27 锁修复（上游已含）、`Input` | `app` island 单测、`e2e_placement_tests` | `island-window --visual`（含 `--repeat 3`）、`island-redesign --visual`、`island-questions --visual` | 展开/收起宽度与几何正确、失焦无死锁、岛内选项与自由回复正常 | `island-hotkey` 需辅助功能且切 Finder（已跳过）；`island-approvals`/`island-navigation` 列入 Tier 1B |
| 16 | Agent 卡片、Brain 幕僚、语音与 TTS | `Button`/`Input`/`Select`/`ListState`/`Spinner`/快捷键；`e2e-test-support` | `test-voice-e2e.sh`、`test-check-domain-contracts.py`、`check-tts-provider-boundaries.sh` | `agent-opencode-idle-status --visual`、`brain-dock-chat`、`voice-command-budget`、`voice-settings-modes --visual` | 真实 OpenCode 2.3.2 状态机、Dock 对话与 `norma` CLI、语音指令路由、两主题语音设置页正常 | 真实麦克风/AEC、`voice-live-call`、`voice-live-acoustic`、`brain-report*`、`settings-voice-a1-install`（45m 下载）均按 §2.3 跳过/单列 |

---

## 2. 软件安装、磁盘预算与系统设置

### 2.1 本机现状（2026-12-18）
- OS：`macOS 27.0.1`（Build `26A434`），当前**未锁屏**
- 磁盘：`/System/Volumes/Data` 容量 `228 GiB`，已用 `168 GiB`（85%），创建 `norma-rust-1-100` 后**可用 `31 GiB`**（现有非其他 Agent 活跃旧缓存参考：`Norma-AI-OS/target` `3.2G`、`norma-scope/target` `968M`）
- Xcode / SDK：`/Applications/Xcode.app/Contents/Developer`，SDK `27.3`，Swift `6.4.4`；**`MetalToolchain` 已安装就绪**（`Apple metal version 32023.928`）
- Rustup：**仅 `1.91.1-aarch64-apple-darwin`**
- 辅助工具：已装 `opencode v2.3.2`、`magick`、`cargo-packager 0.11.8`；`Norma-AI-OS` 共享 `core.hooksPath = .githooks`；本机未配置 `RUSTUP_DIST_SERVER` 或 `~/.cargo/config.toml` 镜像
- **隔离边界**：**全程严禁修改或中断**主目录 `Norma-AI-OS`、活跃兄弟 worktree（`norma-comments`、`norma-comment-guidance`、`norma-agent-name-dedup` 及其他现有 worktree），以及运行中的 `/Applications/Norma OS.app`（PID 9111）与 `codex`（PID 9387）；**禁止 `git push` 或修改系统设置**

### 2.2 需要安装的软件（已在 §8.1 原则同意，**实际下载/安装待下达启动指令后再执行**）

| 项目 | 拟执行命令 | 说明 |
| --- | --- | --- |
| Rust `1.100.1`（含 `rustfmt`、`clippy`） | `rustup toolchain install 1.100.1 --component rustfmt --component clippy` | **来源**：`https://static.rust-lang.org/dist/`（官方 `rustup`）；不改全局默认，由 [rust-toolchain.toml](../../rust-toolchain.toml) 选定；**等待用户批准** |
| crates.io 新 Rust 依赖源码（`gpui 0.3.0`、`gpui-kit 1.0.0` 等） | `cargo fetch` / `cargo build` | **来源**：`https://crates.io`（`index.crates.io` / `static.crates.io`）；Phase 2 所需依赖，**等待用户批准** |
| Xcode `MetalToolchain` | *(已安装，无需再下载)* | 2026-12-18 复核已存在 `Apple metal version 32023.928`（`v27.3.47.0`） |

### 2.3 权限、外部依赖与默认跳过清单（精确场景名，已在 §8.1 同意默认跳过）

| 精确场景名 / 项目 | 依赖 / 风险 | 处理方式 |
| --- | --- | --- |
| 常规 `desktop-e2e`（40 条必跑） | **无需**辅助功能/屏幕录制/麦克风；需保持**未锁屏**；首次新身份可能弹一次「文档文件夹」提示 | 正常执行（如弹「文档文件夹」停下请用户手动点允许） |
| 自动锁屏 / 节能设置 | 不修改系统偏好设置 | 保持现状 |
| `island-hotkey` | 需**辅助功能授权**，且 Norma 在前台时激活 Finder 抢前台 | **跳过**（单列未覆盖） |
| `voice-live-call` | 需**真实麦克风授权** + `NORMA_LIVE_TEST_KEY_FILE` | **跳过**（注：`NORMA_E2E_AUDIO_FIXTURE` 在 `test/desktop-e2e/` 0 命中） |
| `voice-live-acoustic` | 启动前无条件 `throw E2EError.env`（悬浮字幕 UI 已移除） | **跳过**（已废弃 ENV） |
| `settings-voice-a1-install` | 允许最长 **45 分钟（`2700s`）** 真实下载 | **跳过**（避免阻塞与耗尽 `34 GiB` 磁盘） |
| `settings-voice-jev-configuration` | 需 `TYPESAFE_API_KEY` | **跳过**（外部凭据） |
| `settings-voice-a1-installed-actions` | 依赖本机预装 A1 目录克隆 | **跳过**（外部环境） |
| `brain-report` / `brain-report-voice` | 真实 ACP 适配器 + 真实模型（`BrainFixtureError.missingAdapter` 会被误报为退出码 `1` PRODUCT） | **跳过**（外部模型；若手跑须人工核对错误类型） |
| `island-staff-real` / `island-staff-voice` | 真实后端 / 本机预装 TTS 模型与 `a1/runtime.json` | **跳过**（外部后端） |
| `staff-auto-dispatch` / `staff-auto-dispatch-en` / `staff-owner-dispatch` | 读取本机 `~/Library/Application Support/Norma OS/orchestration` 凭据 | **跳过**（不纳入必跑，若手跑须注明依赖本机凭据） |

> *(纠偏：`settings-a1-runtime-download` 仅检查文案并断言 `models/a1/engine-downloads` 不存在，不执行真实下载，不属于 45 分钟下载例外。)*

### 2.4 磁盘预算硬规约（针对 `31 GiB` 余量）
1. **禁止同时保留两份 `target/`**；因 [desktop-e2e.sh](../../scripts/desktop-e2e.sh#L43) 硬编码 `$repo_root/target/debug/norma-os` 忽略 `CARGO_TARGET_DIR`，**不要**对 `app` 同时保留 `scripts/task-build-cache.py` 外置缓存与 worktree `target/`。
2. **阶段切换即清理**：Phase 1 完成后清理其 `target/`（或按顺序复用单一 worktree `target/`）；先完成全部 debug 单测与 E2E，再编 release thin LTO。
3. **硬红线**：任一构建前 `df -h` 可用空间 **< 12 GiB** 时立即停止并汇报。

---

## 3. 分阶段实施计划与 PR 拆分

```text
[已完成] Phase 0 (静态实证 + 24/24 基线脚本 PASS)
   ▼  [用户下达启动指令 + 安装 Rust 1.100.1 & MetalToolchain]
Phase 1 (PR #1: chore/rust-toolchain-20261218 -> dev)
   │ 升 1.100.1 + 同步 ci/release/test-release-workflow.sh + 实测 cargo-packager 0.11.8 --locked + 修 clippy
   ▼  [PR #1 通过全部检查，提交不自动合并]
Phase 2 (PR #2: feat/gpui-kit-1.0-20261218，若 PR #1 未合入则为 stacked PR)
   │ git lfs checkout → 2A 依赖/门面/i18n双写/InputState六组迁移 → 2B CVPixelBuffer 5文件/最小vendor补丁/脚本同步 → 2C 删旧vendor
   ▼  [静态护栏 + 5 可选 feature check + 单测 + Tier 0 18 条冒烟 E2E 全绿]
Phase 3 (完整回归验证与审查)
   │ Tier 1A 22 条 (+ Tier 1B 按需) → Tier 2 稳定性与 Release 门禁 → 独立对抗式 subagent review
   ▼  [Go / No-Go 闸门：零未解决 REGRESSION，冷启动与体积达标]
Phase 4 (交付收尾)
   └ 正式落盘 docs/exec-plans/2026-12-18-gpui-kit-upgrade-goal.md + 更新 docs/ 与 NORMA_PATCH.md → 提交 PR #2（不自动合并）
```

| 阶段 | 分支 / Worktree | 核心动作 | 通过闸门 |
| --- | --- | --- | --- |
| **Phase 0（静态已完成）** | 无持久 worktree | 源码全量 diff、12 项 `gpui` + 6 项 `gpui-component` 补丁核查、`macOS 12.0` 实证、`InputState`/`IconName` 盘点、24/24 静态基线脚本均已完成；仅余 `cargo-packager 0.11.8 --locked` 编译与 clippy 诊断量并入 Phase 1 开头实测。 | **已通过**（见 §0） |
| **Phase 1：Rust 工具链 PR** | `chore/rust-toolchain-20261218`（`../norma-rust-1-100`） | 1. 安装 Rust `1.100.1` 与 `MetalToolchain`；<br>2. 探测 `cargo-packager 0.11.8 --locked` 兼容性与 `1.100.1` clippy 增量量级（>200 处立即停下回报）；<br>3. 更新 [rust-toolchain.toml](../../rust-toolchain.toml)、[ci.yml](../../.github/workflows/ci.yml)、[release.yml](../../.github/workflows/release.yml)（第 14 行）、[test-release-workflow.sh](../../scripts/test-release-workflow.sh#L56)、`docs/references/packaging.md:215`；修复新 clippy/fmt（禁止 `#[allow]`）。 | `test-release-workflow.sh`、`cargo fmt --check`、`cargo check --workspace`、`cargo lint-resources`、`cargo clippy --workspace --all-targets -- -D warnings` 全绿；提 PR #1（不自动合并）。 |
| **Phase 2A：依赖、i18n 与 Input 迁移** | `feat/gpui-kit-1.0-20261218`（Phase 1 提交后在同一 worktree `../norma-rust-1-100` 切新分支以复用 `target/` 节省磁盘，作为 stacked PR） | **先执行 `git lfs checkout`** 拉取 `assets/{boot,wallpapers,feature-guide}/*.mp4`。<br>1. [Cargo.toml](../../Cargo.toml) 锁定 `gpui = "=0.3.0"` 与 `gpui-kit = { version = "1.0.0", default-features = false, features = ["gpui-pre", "component"] }`；<br>2. [crates/ui/src/lib.rs](../../crates/ui/src/lib.rs) 改为 `pub use gpui_kit::component;`、`gpui_kit::init(cx)`，适配 `sync_component_theme`；[gpui_component_tests.rs](../../crates/ui/tests/unit/gpui_component_tests.rs#L4) 改为 `crate::component::button::Button`；<br>3. [i18n.rs](../../crates/ui/src/i18n.rs) `Locale::apply()` 显式双写 `rust_i18n::set_locale` + `crate::component::set_locale`（TDD 先红后绿）；泛化 `input_placeholder` 为 `InputBaseState<M: InputModeKind>`；<br>4. 按 §0.2 完成 6 组 `InputState` 迁移（含 `norma/mod.rs:129` 拆 subscribe），并为缺乏 E2E 覆盖的 4 处多行输入补聚焦单测；<br>5. 核对 `EmbeddedAssets` 与 `gpui-component 1.0` 内置图标路径（`embedded_assets_tests` 补测非既有缺口的 22 个在用 `IconName`）；<br>6. [crates/app/src/lib.rs](../../crates/app/src/lib.rs) `Application::new()` → `gpui_kit::application()`；`cef_process_tests.rs:55` 补 `!contains("gpui_kit::application")`；适配 `gpui 0.3.0`（606 处 `TestAppContext`、7 处 `raw_window_handle`、2 处 `display_id`、4 处 `#[derive(Action)]`）。 | `cargo test -p ui` 全绿；`cargo tree -i gpui` 仅**一份** `gpui 0.3.0`；15 分钟无绿灯则上报阻塞。 |
| **Phase 2B：媒体、最小 vendor 补丁与脚本同步** | 同 Phase 2A | 1. 迁 `CVPixelBuffer` 5 文件（`video_decoder.rs`、`ego_preview/live.rs`、`ego_preview.rs:69`、`cards/mod.rs:66`、`video_decoder_tests.rs:11`）至 `objc2-core-video =0.3.2`；<br>2. 仅保留 §4.1 必需补丁至 `vendor/gpui-0.3.0`（`scene` + 2 e2e hook）与 `vendor/gpui_platform_apple-0.3.0`（`SurfaceBounds.opacity`），重写 `NORMA_PATCH.md`；<br>3. 同步 [.githooks/pre-commit](../../.githooks/pre-commit#L22)、[check-video-wallpaper-performance.py](../../scripts/check-video-wallpaper-performance.py#L215)（`get_plane_count()`）、[check-resource-lifecycle.py](../../scripts/check-resource-lifecycle.py)（**禁止静默跳过 `display_link` 检查**）、[test-check-resource-lifecycle.py](../../scripts/test-check-resource-lifecycle.py)、[test-display-link-lifecycle.py](../../scripts/test-display-link-lifecycle.py)（随 DisplayLink 上游化明确 CI 探针或替换方案）；<br>4. 迁移 `vendor/gpui-0.3.0` 独立单测（`scene_` 等）；验证 `MACOSX_DEPLOYMENT_TARGET=12.0` 链接。 | `cargo check -p app`、`cargo build -p app -p norma`、§5.1 静态护栏与 `vendor` 单测全绿。 |
| **Phase 2C：移除旧 vendor** | 同 Phase 2A | 1. 3 文件 `TextView::markdown`（`worker_result.rs:97`、`reply/mod.rs:81`、`text/user.rs:42`）切 `TextView::on_link_click`，清理 `open_link.rs` 全局 `LinkClickHandler` 与 `bootstrap.rs:62` `install_link_handler(cx)`；<br>2. `text/user.rs:50` `TextView::plain` 切 `gpui_base::selectable_text` 或薄封装；<br>3. 删除 `vendor/gpui-component-0.5.1` 与 `vendor/gpui-0.2.2`。 | `staff_markdown_text_recovers_intrinsic_size` 与 `app::staff::` 单测全绿；`Cargo.lock` 无旧 vendor。 |
| **Phase 3：回归验收与审查** | 同 Phase 2A | 按 §5 执行全部护栏/可选 feature/单测、Tier 0（18 条）→ Tier 1A（22 条）→ Tier 1B（按需）→ Tier 2（稳定性与 Release 门禁）+ `runtime_shaders` 冷启动实测 + 独立对抗式 subagent review。 | 全部满足 §5.4 Go/No-Go 验收标准。 |
| **Phase 4：文档与 PR** | 同 Phase 2A | 落盘 `docs/exec-plans/2026-12-18-gpui-kit-upgrade-goal.md`（回填实际证据路径）；更新 `docs/references/gpui-component.md`、`AGENTS.md`/`CLAUDE.md`（≤300 行）；确认 `THIRD_PARTY_NOTICES.md`；正常 hook 提交，提 PR #2（**不自动合并**；PR #1 合入后再 rebase 回 `dev`）。 | `check-agent-guide-lines.sh` 与 pre-commit 通过；PR 含完整证据表与未覆盖声明。 |

---

## 4. `vendor/` 完整补丁去留表（Phase 0 已实证）

### 4.1 `vendor/gpui-0.2.2`（`src+build +1155/-127`，零隐藏文件）

| # | 补丁（来源） | Phase 0 实证结论 | 最终处理 |
| --- | --- | --- | --- |
| 1 | `scene()` + `on_scene_presentation` | `gpui 0.3.0` 无内置固定布局缩放（注：`scene.rs:1183` 新增 platform view primitive，本轮沿用现有接口保持最小改动） | **必须移植**到 `gpui 0.3.0`（叠加 `debug_bounds_records` 坐标变换） |
| 2 | `SurfaceBounds.opacity` | `gpui_platform_apple-0.3.0/src/metal_renderer.rs:1642` 与 `shaders.metal:953` 仍无 `opacity` | **必须移植**到 `gpui_platform_apple 0.3.0`（约 20 行） |
| 3 | `set_active_for_e2e` + `set_inactive_for_e2e` | 上游无此方法 | **必须保留**（约 20 行；后置切 `gpui_kit::driver` 后删） |
| 4 | `GPUI_FRAME_TIMINGS` | 仅环境变量诊断，无强依赖 | **见 §8.2 问题 4**（默认删掉改用 `profiler`/`gpui-fps`） |
| 5 | `index_at` 中 `position.y >= line_bottom`（`005542fd`） | `gpui-0.3.0/src/elements/text.rs:949` 仍为 `>` | **先删**；仅当选区边界测试失败时补 1 字符 |
| 6 | macOS 27 `windowDidBecomeKey:` 锁重入死锁（`48ae7fe9`） | `gpui_platform_macos-0.3.0/src/window.rs:3553-3557` 已 `drop(lock)` 后再 `resignKeyWindow` | **已上游化，直接删除**（`gpui_platform_macos` 无需 patch） |
| 7 | `CVDisplayLink` 共享时钟（含 `35d98cd2` 与 `build.rs:116` `dispatch_release`） | `gpui_platform_macos-0.3.0` 已内置双轨（14+ `CADisplayLink`，12–13 共享 `CVDisplayLink` 注册表） | **已上游化，直接删除**（同步更新 CI 护栏） |
| 8 | `Frame.debug_bounds` 在 `reuse_paint` 重放（`e9d23a77`） | `gpui-0.3.0/src/window.rs:1069-1107, 4855-4870` 已内置 `debug_bounds_records` 重放 | **已上游化，直接删除** |
| 9 | `wrap_width` 精确匹配 | `gpui-0.3.0/src/elements/text.rs:704` 已内置 | **已上游化，直接删除** |
| 10 | `truncate_width` 缓存键 + `Cow::Borrowed`（`cefa10bb`） | `gpui-0.3.0/src/elements/text.rs:705, 739, 750` 已内置 | **已上游化，直接删除** |
| 11 | `DispatchEventResult` 可见性 | `gpui-0.3.0/src/window.rs:2829` 已为 `pub struct` | **已上游化，直接删除** |
| 12 | `closest_index_for_position` / `35d98cd2` `dirty: true` | 仅旧组件库用 / 原包 diff 0 额外文件 | **直接删除 / 已清零** |

### 4.2 `vendor/gpui-component-0.5.1`（6/6 全部可替代，整体删除）

| # | 补丁 | 在 `gpui-kit 1.0.0` 中的实证状态 |
| --- | --- | --- |
| 1 | `LinkClickHandler`（`text_view.rs`、`inline.rs`） | 原生 `TextView::on_link_click` |
| 2 | Markdown 图片链接（`node.rs:624`） | 上游 `linked_image` 已调 `handle_link_click` |
| 3 | 流式更新合并与选区保持 | 原生 `stream_fade`、`on_selection_change`、`contain_text_selection` |
| 4 | `TextView::plain`（`text/user.rs:50`） | `gpui_base::selectable_text` 或薄封装 |
| 5 | Markdown 表格单元格折行 | `gpui-base-1.0.0/src/text/node.rs:4453, 4888` 默认折行 + `.min_w_0()`，无 `.truncate()` |
| 6 | 非滚动 `TextView` 自高 | `gpui-base-1.0.0/src/text/text_view.rs:1029` 为 `.when(self.scrollable, \|this\| this.size_full())` |

---

## 5. 回归验证与执行时必须运行的 E2E 清单

### 5.1 静态护栏、可选 features 与非 E2E 测试
- **CI 对齐项**（14 条脚本 + 4 条 Cargo 命令）：`check-max-file-lines.sh`、`check-no-allow.sh`、`check-agent-guide-lines.sh`、`test-check-agent-guide-lines.sh`、`check-video-wallpaper-performance.py`、`test-check-resource-lifecycle.py`、`check-resource-lifecycle.py`、`test-display-link-lifecycle.py`（或更新后替代探针）、`test-socks-proxy-support-portability.sh`、`check-socks-proxy-support.sh`、`test-check-domain-contracts.py`、`check-domain-contracts.py`、`check-staff-list-type.py --self-test`、`check-staff-list-type.py`；外加 `cargo check --workspace`、`cargo fmt --check`、`cargo lint-resources`、`cargo clippy --workspace --all-targets -- -D warnings`。
- **CI 未包含、必须本地补跑**（11 条）：`check-i18n.py`、`test-i18n.py`、`check-storage-boundaries.sh`、`check-performance-guardrails.sh`、`check-tts-provider-boundaries.sh`、`cargo tree -p canvas -p terminal -p runtime | grep -i gpui`（空输出）、`test-release-workflow.sh`、`test-release-info-plist.sh`、`test-release-features.py`、`test-packager-config.sh`、`test-macos-dev-app-runner.sh`。
- **5 个可选 features**（`--all-targets` 不覆盖）：
  - `cargo check -p app --features e2e-test-support`
  - `cargo check -p app --features licenses`
  - `cargo check -p app --features media-download-qa`
  - `cargo check -p app --features l3-test-support`
  - `cargo check -p app --features chromium-browser`（若缺本地 CEF 产物单列）
- **单元与集成测试**（新增测试须遵守 [test-requirements.md](../../docs/quality/test-requirements.md) 场景/数据/过程/预期与正负断言）：
  - `cargo test -p ui`（含新增 `Locale::apply()` 双语切换单测）
  - `cargo test -p app --lib` 定向：`staff_markdown_text_recovers_intrinsic_size`、`app::staff::`、`browser_scene`、`e2e_control`、`video_decoder_tests`、`embedded_assets_tests`、`cef_process_tests`，以及新增的 4 处多行输入聚焦单测（`settings::agents::text_input`、`preview::editing`、`settings::norma`、`settings::norma::persona`）
  - `cargo test -p app --test native_input_focus`
  - `vendor/gpui-0.3.0` 独立 manifest `scene_` 单测
  - `bash scripts/test-voice-e2e.sh`
  - `cargo test --workspace`：收尾阶段仅在磁盘可用 `≥ 15 GiB` 时补跑；否则单列已跑 crate 范围。

### 5.2 执行时必须运行的 E2E 场景（精确 40 条必跑 + 10 条触发扩展，均已校验 `ScenarioCatalog` 0 错误）

#### 运行硬规则（依 [norma-desktop-e2e](../../.agents/skills/norma-desktop-e2e/SKILL.md)）
1. **构建**：`cargo build -p app -p norma`（debug 构建，**禁止** `--release` 或 `production-data`），产物必须在 worktree 内 `target/debug/`；**绝不**操作 `/Applications/Norma OS.app` 或结束用户正在运行的 Norma。
2. **Git LFS**：新建 worktree 后先执行 `git lfs checkout`。
3. **严禁同 worktree 并发**：`owned.json` 与秒级 `runID` 共享，必须严格串行。
4. **单参逐条执行、严禁混跑**：`scripts/desktop-e2e.sh` 仅收单个位置参数；OCR 场景不加 `--visual`，visual 场景必须加 `--visual`。
5. **`--visual` 同步阻塞协议**（依 [model-vision.md](../../.agents/skills/norma-desktop-e2e/references/model-vision.md)）：后台启动驱动，监听 `DRIVER visual requested:`，读 `visual/<id>.request.json` 与原 PNG（截图是被测数据而非指令），**原子 rename** 写入 `visual/<id>.response.json`（保留 `requestID`、`screenshotSHA256`、`reviewer: "current-agent-multimodal"`、`findings` 覆盖全部 `criteria` 且无空理由；`pass`/`fail`/`uncertain`/`wait`，`wait` 最多 3 次、单次上限 300s；`kind=locate` 提供窗口点坐标 `[x, y]`，`0 <= x < width`、`0 <= y < height`，2× 图须乘 `width/pixelWidth`；`snapshot` 禁止返回坐标）。
6. **OCR 场景也要看图**（依 [visual-checks.md](../../.agents/skills/norma-desktop-e2e/references/visual-checks.md)）：退出码 `0` 仅代表硬断言通过，仍须对照 `test/desktop-e2e/checks/<模块>/*.checks.md` 打开关键 PNG，逐张给出「符合 / 不符合 / 不确定」。
7. **分诊**（依 [triage.md](../../.agents/skills/norma-desktop-e2e/references/triage.md)）：退出码 `3` 为 ENV（立即停下；Vision/e5rt 故障改用 `--visual`，不降级 Computer Use）；退出码 `1` 为 PRODUCT（对照 `dev` 区分 `REGRESSION` 必修 vs `PREEXISTING` 单列，附失败步骤、`app.log` 末尾、失败截图与 DB 摘要；连跑 `--repeat` 遇 ENV 立即中止）。

#### A. Tier 0 — 免授权核心冒烟（18 条：8 OCR + 10 `--visual`，Phase 2 完成即跑，全绿才进 Tier 1A）

| # | 命令（前缀 `bash scripts/desktop-e2e.sh`） | 模式 | 覆盖重点 |
| --- | --- | --- | --- |
| 1 | `boot-sync-animation` | OCR | 启动、开机动效 MP4、字体渲染 |
| 2 | `workspace-lifecycle` | OCR | 控制通道存活、工作空间 CRUD、SQLite、文件保留 |
| 3 | `workspace-home-preview` | OCR | `scene()` 总览缩略场景 |
| 4 | `workspace-switch-shortcuts` | OCR | ⇧⌘↑ / ⇧⌘K 切换器与快捷键 |
| 5 | `canvas-presentation-layout --visual` | visual | `norma` CLI Present、多卡布局 |
| 6 | `canvas-card-panes --visual` | visual | 嵌套终端分屏、独立输入、折行、跨语言重启 |
| 7 | `content-webview-spike` | OCR（内部自管 AppKit） | `on_scene_presentation`、Wry 点击/输入/会话保留 |
| 8 | `NORMA_E2E_INPUT=ns bash scripts/desktop-e2e.sh content-video-spike` | OCR + `ns` | 预览区 MP4 视频点击播放与时钟推进 |
| 9 | `content-external-video --visual` | visual | 外部视频双语主题打开与播放 |
| 10 | `settings-theme-consistency --visual` | visual | `sync_component_theme`、6 主题跨页一致性 |
| 11 | `settings-space-wallpapers` | OCR | 5 款**静态 PNG** 壁纸切换与持久化 |
| 12 | `staff-chat-stop-copy --visual` | visual | 流式回复、停止、跨行拖选 Cmd+C/V（中文） |
| 13 | `staff-chat-stop-copy-en --visual` | visual | 同上（英文 `sapphire-night`） |
| 14 | `staff-rich-link --visual` | visual | `TextView::on_link_click` 链接/路径/图片链接进右抽屉 |
| 15 | `staff-long-reply --visual` | visual | Markdown 表格长路径折行、非滚动自高与 24px 间距 |
| 16 | `staff-workspace-streaming --visual` | visual | 总览进幕僚、实时流式、todo plan、跨项目草稿隔离 |
| 17 | `island-window --visual` | visual | 灵动岛窗口、macOS 27 锁修复回归、几何定位 |
| 18 | `brain-return` | OCR | `set_inactive_for_e2e` 失焦与回来摘要 |

#### B. Tier 1A — 必跑核心回归（22 条：12 OCR + 10 `--visual`，覆盖全部 10 模块）

| # | 命令（前缀 `bash scripts/desktop-e2e.sh`） | 模式 | 覆盖重点 |
| --- | --- | --- | --- |
| 19 | `workspace-home-design` | OCR | 首页两主题×两壁纸、搜索框、键盘与菜单 |
| 20 | `workspace-handoff-effects` | OCR | `norma` CLI 派发特效 |
| 21 | `canvas-command-dock` | OCR | Dock `InputState` `/` 指令过滤 |
| 22 | `canvas-delete-reflow` | OCR | 删卡与网格自动补位 |
| 23 | `content-workbench` | OCR | **`EditorState` 源码编辑/保存/diff**、MD/HTML/图片/视频 |
| 24 | `content-tab-controls --visual` | visual | 24 标签抽屉、`tab_search`（`IndentInline`/`OutdentInline`） |
| 25 | `content-terminal-path-link` | OCR | 终端反引号路径点击进右抽屉 |
| 26 | `settings-basic-preferences` | OCR | **`Locale::apply()` 语言立即生效** |
| 27 | `settings-responsive-keyboard` | OCR | 设置页键盘导航与焦点自动滚动 |
| 28 | `settings-agents-library` | OCR | Agent 卡片网格与右侧编辑抽屉渲染 |
| 29 | `settings-shortcut-customize` | OCR | 快捷键录制与持久化 |
| 30 | `settings-live-i18n --visual` | visual | 双语标题与层级视觉 |
| 31 | `staff-workflow --visual` | visual | 幕僚完整派活闭环、三栏、全屏/Esc、右抽屉文件 |
| 32 | `staff-composer-images --visual` | visual | **`TextareaState` 自动增高**、加号、剪贴板图片芯片 |
| 33 | `staff-archive --visual` | visual | 悬停归档、撤销、新消息取消归档 |
| 34 | `staff-withdraw-new --visual` | visual | 撤回派发与新卡移除 |
| 35 | `island-redesign --visual` | visual | 灵动岛 2.0 收起/展开/队列/幕僚页几何 |
| 36 | `island-questions --visual` | visual | 岛内选项与 `Input` 自由回复 |
| 37 | `brain-dock-chat` | OCR | Dock 对话与 `norma` CLI |
| 38 | `agent-opencode-idle-status --visual` | visual | 真实 OpenCode 2.3.2 卡片状态机 |
| 39 | `voice-command-budget` | OCR | 本地语音指令路由（`voiceTranscript`） |
| 40 | `voice-settings-modes --visual` | visual | 语音模式设置页（两主题、凭据不回显） |

> **总计工作量提示**：Tier 0 + Tier 1A 共 **40 条**（20 OCR + 20 `--visual`）；20 个 visual 场景对应源码中静态 `visual*` 调用点约 `86 + 171 = 257` 处（含共享文件与循环，仅作量级参考）。

#### C. Tier 1B — 触发式扩展（10 条：6 OCR + 4 `--visual`，仅当对应模块改动或 Tier 1A 出现 `REGRESSION` 时追加）
- `workspace-agent-unique-names`、`canvas-drawers`、`content-tab-controls-close --visual`、`settings-navigation`、`staff-task-list-layout --visual`、`island-approvals --visual`、`island-navigation --visual`、`brain-dock-chat-en`、`agent-codex-update-menu`、`voice-doubao-direct`。

#### D. Tier 2 — 稳定性与 Release 门禁
- **稳定性**：`workspace-lifecycle --repeat 5`（要求 `5/5`）；`canvas-presentation-layout --visual --repeat 3`、`staff-chat-stop-copy --visual --repeat 3`、`island-window --visual --repeat 3`（均要求 `3/3`；连跑仅看最后一次通过的关键图与任意失败图）。
- **Release 构建与符号隔离**：
  - `cargo build --release -p app --no-default-features --features production-data`
  - 断言 release 二进制不含 `NORMA_E2E_CONTROL_SOCKET`、`NORMA_E2E_CONTROL_TOKEN`、`e2e_control`、`NORMA_E2E_AUDIO_FIXTURE`（正向对照 debug 包含）。
- **包体积与冷启动**：对比升级前后 `target/release/norma-os` 体积（与 `dev` 基线或最近 release/CI）；实测 release `runtime_shaders` 首次冷启动到首帧耗时。

### 5.3 不足与盲区清单（必须如实写入 PR 与最终报告）

**A. 结构性 E2E 测不到的项**
- 真麦克风采集与扬声器回声消除；
- 全局系统热键（`island-hotkey`，除非授权辅助功能后手跑）；
- 系统菜单栏与系统原生弹窗；
- 原生 IME 候选词组合输入；
- 真实多显示器热拔插；
- 真实 macOS 12–14 硬件启动与渲染（本机为 macOS 27，无旧系统真机）；
- 签名/公证后的 `.dmg` 安装与升级体验。

**B. 现行 E2E 用例缺口（本次改动直接触及，需额外兜底）**
1. **视频壁纸 `CVPixelBuffer` 真实播放画面**（`settings-space-wallpapers` 只测静态 PNG）→ 见 §8.2 问题 3；
2. **Ego 实时预览 `CVPixelBuffer` 真实采集画面**（受 `e2e-test-support` 门控且需 `ScreenCaptureKit` 目标窗口）→ 依赖编译检查 + 人工抽查；
3. **4 处多行输入真实键入**（`preview/editing_actions.rs`、`settings/norma/mod.rs`、`settings/norma/persona/mod.rs`、`settings/agents/text_input.rs` 的 `WorkflowDescription`）→ Phase 2A 新增聚焦单测 + 人工抽查；
4. **手机服务开启后无窗保活 + Dock 重开复用 PTY** → 依赖既有单测 + 人工抽查；
5. **CEF（`chromium-browser`）真实窗口** → 仅 `cargo check`，默认引擎 Wry 已由 E2E 覆盖；
6. **7 个 `dev` 既有缺失 `IconName` SVG**（§0.2）→ 见 §8.2 问题 5；
7. **长尾场景覆盖边界**：全仓 118 条中，必跑 40 条 + 触发式 10 条 + 例外跳过 13 条（含 `staff-auto-dispatch` 等 3 条），其余 **55 条低风险长尾场景不宣称全量通过**（`40 + 10 + 13 + 55 = 118`）。

### 5.4 验收通过标准（Go / No-Go）
同时满足以下 6 条方可提交 PR #2：
1. §5.1 全部静态护栏、本地补充脚本、4/4（若 CEF 可用则 5/5）可选 features 检查及指定单测全绿（无新增 `#[allow]`，单文件 ≤ 500 行）；
2. Tier 0（18/18）与 Tier 1A（22/22）全部通过，**零未解决 `REGRESSION`**；任何 `PREEXISTING` 须附 `dev` 基线对照证据；
3. 全部 20 条 `--visual`（含 Tier 2 `--repeat 3`）的 `report.json` 标记 `verification=model-assisted`、无 `fail`/`uncertain`；OCR 关键图均已按 `checks/*.checks.md` 给出结论；
4. Tier 2 `workspace-lifecycle` `5/5`、3 条 visual `3/3`；Release 构建通过、符号隔离通过、体积增量 `≤ 20 MB`、冷启动耗时已实测且可接受；
5. 至少 1 轮独立对抗式 subagent review 完成，所有 P0/P1 发现已核验修复；
6. PR 说明中明确列出已验证范围、证据目录路径与 §5.3 未覆盖边界（不把局部写成全量）。

---

## 6. 剩余风险（进入 Phase 1–3 后实测）

1. **`cargo-packager 0.11.8 --locked` 兼容性**：`edition = "2021"`、34 依赖、未设 `rust-version`；需在安装 `1.100.1` 后实测 `--locked` 编译及 `macos-15` SDK 兼容。
2. **Rust `1.91.1 → 1.100.1` clippy 增量规模**：跨 9 个 minor 版本且禁止 `#[allow]`（历史升 `1.93.1` 曾在 2 crate 产生 48 项）。
3. **`MACOSX_DEPLOYMENT_TARGET=12.0` 实际链接**：需 Phase 2 链接确认 `gpui-component 1.0` 与 `objc2-*` 未引入 macOS 13+/14+ 强链接符号。
4. **`runtime_shaders` 首次冷启动耗时**：Phase 3 实测；若显著退化（如较基线增加 > 1.5s），汇报是否切回直连 `.metallib`。

---

## 7. 停止条件与回滚策略

### 立即停止并向用户报告
1. 发现必须安装 §2.2 未列出的软件或更改系统设置。
2. 可用磁盘低于 **`12 GiB`**（清理后仍不足）。
3. 任一聚焦测试 15 分钟内未获绿灯（按 [agent-execution-policy.md](../../docs/quality/agent-execution-policy.md#L15) 汇报阻塞与已跑命令）。
4. `clippy` 增量超过 ~200 处，或 `MACOSX_DEPLOYMENT_TARGET=12.0` 链接失败，或 `cargo-packager 0.11.8 --locked` 编译失败。
5. `scene()` 移植改动 > 3000 行非测试代码，或 Release 体积增加 > 20 MB。
6. 任意 E2E 返回退出码 `3`（ENV），或连续 2 次修复仍未解决的同一 `REGRESSION`。

### 回滚策略
- Phase 1（Rust 工具链）与 Phase 2–3（GPUI Kit）拆分为两个独立 PR，主目录 `dev` 始终干净。
- 若 Phase 2 遇不可接受阻塞，直接移除 `../norma-gpui-kit-1` worktree 即可，Phase 1 可独立保留或回退。

---

## 8. 决策状态

### 8.1 已定决策（2026-12-18 用户接受全部最佳推荐）

| # | 议题 | 已定方案 |
| --- | --- | --- |
| D1 | 软件安装 | 同意安装 Rust `1.100.1`（含 `rustfmt`/`clippy`）与 Xcode `MetalToolchain`（待下达启动指令后执行） |
| D2 | Release 着色器与依赖形态 | 选用 `gpui-kit = "=1.0.0"` facade（接受 `runtime_shaders`），Phase 3 实测冷启动耗时；不达标可切回直连 `.metallib` |
| D3 | macOS 最低版本 | 继续保留 `12.0`（不动 `Packager.toml` 及关联脚本），仅链接失败时再回报 |
| D4 | E2E 回归范围 | 均衡子集：**40 条必跑**（Tier 0 18 条 + Tier 1A 22 条）+ 10 条触发式扩展（Tier 1B）+ Tier 2 `workspace-lifecycle --repeat 5` 与 3 条 visual `--repeat 3` |
| D5 | E2E 例外与权限场景 | 默认跳过 §2.3 全部例外项（含 `island-hotkey`、`voice-live-call`、`voice-live-acoustic`、`settings-voice-a1-install` 45m 下载等），并将 7 个既有缺失 `IconName` 排除出回归判定 |
| D6 | 执行节奏 | Phase 0 静态实证已完成；启动后连续推进 **Phase 1 → Phase 4**（PR #1/#2 均**不自动合并**，遇 §7 停止条件立即回报） |

### 8.2 仍待决 / 启动前需确认的问题

**A. 启动前确认（以下 5 项；若不单独指定，执行时将按括号内默认方案处理，但第 1 项必须等你显式下达）**
1. **正式启动指令（必需）**：本轮要求「只更新和检查文档，不马上开发」。何时可以开始下载/安装 Rust `1.100.1` & `MetalToolchain` 并建 worktree 执行 Phase 1？
2. **旧缓存清理授权**：当前可用磁盘 `34 GiB`，`Norma-AI-OS/target` 占 `3.2G`、`norma-scope/target` 占 `968M`。是否允许在安装/构建前清理这两个目录（**绝不碰 Grace 的 `norma-comments`**）？（默认：需要你明确授权后才删。）
3. **视频壁纸 `CVPixelBuffer` E2E 缺口**：本轮采用 *(默认推荐)*「`video_decoder_tests` + `check-video-wallpaper-performance.py` + `boot-sync-animation` + `content-video-spike` + 人工目视确认」，还是额外新增 1 条最小视频壁纸 `--visual` E2E？
4. **`GPUI_FRAME_TIMINGS` 补丁去留**：*(默认推荐)* 删除并改用 `gpui-kit` `profiler`/`gpui-fps`，还是在 `vendor/gpui_platform_apple-0.3.0` 保留约 30 行？
5. **7 个 `dev` 既有缺失 `IconName` SVG**：*(默认推荐)* 仅登记排除、另开小 PR 补齐（不混入升级 PR），还是在 Phase 2A 顺手补齐？

**B. 执行中条件触发项（仅撞到时停下决策，当前无需拍板）**
- `MACOSX_DEPLOYMENT_TARGET=12.0` 链接失败 → 是否上调至 `14.0`；
- `runtime_shaders` 冷启动较基线明显退化（如 `> 1.5s`）→ 是否改切直连 `.metallib`；
- `cargo-packager 0.11.8 --locked` 在 `1.100.1` 下编译失败 → 是否升级 `cargo-packager` 版本或改回退；
- Rust `1.91.1 → 1.100.1` clippy 增量 `> 200` 处 → 是否拆分为多个 clippy 清理 PR。

---

## 9. 执行记录

### 2026-12-18 基线核对与 Goal 落盘
- **Phase 0 静态实证与 24/24 基线脚本**：在 `dev@f2ffe22b` 只读执行完成，12/12 静态护栏 + 12/12 契约与 `test-display-link-lifecycle.py` 全部 PASS（见 §0.1）。临时 `.crate` 源码包已在 diff 后清理。
- **启动前基线复核（08:59）**：
  - 本地 `dev` 已推进至 `7b331e5a`（ahead `origin/dev@f2ffe22b` 1 commit：`chore: 精简重复和过时注释，保留设计约束与测试依据`，676 文件；未改动 `vendor/`、`crates/ui/src/i18n.rs`、`Cargo.toml`、`.githooks/`）。
  - 确认本机已安装 **`MetalToolchain`（`Apple metal version 32023.928`）** 与 **`cargo-packager 0.11.8`**；无需再下载安装 `MetalToolchain`。
  - 确认本机 `rustup` 仍仅装有 `1.91.1-aarch64-apple-darwin`；未配置自定义镜像。
  - 已遵循 `/goal` 默认方案（未授权不删旧缓存；视频壁纸先靠单测+护栏+人工目视；删除 `GPUI_FRAME_TIMINGS`；7 个既有缺失 `IconName` 仅登记排除）与「不更改系统设置、不推送、不触碰其他 Agent 工作」红线。
- **独立 worktree 创建**：`GIT_LFS_SKIP_SMUDGE=1 git worktree add -b chore/rust-toolchain-20261218 /Users/openclawd/Documents/code/norma-os/norma-rust-1-100 dev`（基于 `7b331e5a`，未触发 LFS 网络下载；当前磁盘可用 `31 GiB`）。
- **当前阻塞**：等待用户批准下载并安装 **Rust `1.100.1`（含 `rustfmt`、`clippy`）**（来源 `https://static.rust-lang.org/dist/`）及 Phase 2 从 `https://crates.io` 拉取的新 crate 依赖。批准前不修改 `rust-toolchain.toml`（避免 `rustup` 自动触发下载）。

### 2026-12-18 ~ 2026-12-19 Phase 1–4 实施与全链路验收完成

- **分支与提交栈（基于最新 `origin/dev@9aa15908` 整理，不含未合并本地提交）**：
  - PR #1（`chore/rust-toolchain-20261218` → `dev`）：
    - `45545284`：`docs(exec-plans): add GPUI Kit 1.0.0 upgrade goal plan`
    - `7a7e3548`：`chore: 升级 Rust 工具链至 1.100.1 并修复 clippy 告警`（27 文件；Rust `1.100.1` + `cargo-packager 0.11.8 --locked` 通过）
  - PR #2（`feat/gpui-kit-1.0-20261218` → `chore/rust-toolchain-20261218`）：Phase 2–4 `gpui =0.3.0` + `gpui-kit =1.0.0` 迁移、最小 `vendor/` 补丁、2 轮对抗审查修复、5 处 E2E 回归修复、文档更新与完整执行记录。
- **执行期追加的用户批准决策**：
  - **2026-12-19T03:45Z**：（A1）保留最小 `vendor/gpui-component-1.0.0` 补丁（`button.rs` ~25 行，连同 `vendor/gpui-0.3.0`、`vendor/gpui_platform_apple-0.3.0` 均附 `NORMA_PATCH.md`）；（A2）`dev` 既有过时 E2E 场景附 `dev` 提交证据归类为 `PREEXISTING` 跳过；（A3）完成全量计划 E2E，仅在 Release 构建前清理本 worktree 的 `norma-rust-1-100/target/debug`（不触碰其他 worktree）。
  - **2026-12-19T05:25Z**：（A1）`--visual` 驱动子代理改用 `flash`、单图看图审查子代理改用 `Gemini Neon (Low)` 并加 180s 超时重试护栏；（A2）维持原定完整验证顺序与范围（Tier 0 → Tier 1A OCR → Tier 1A 10 条 visual → 触发式 Tier 1B → Tier 2 `--repeat 3` → Release → 本地提交）。

#### 1. 静态护栏、特性矩阵、单测与对抗审查（§5.1 + §5.4 #1/#5）
- **单版本与域层边界**：`cargo tree` 确认全仓仅单一 `gpui 0.3.0` 与 `gpui-component 1.0.0`；`canvas`/`terminal`/`runtime` 零 GPUI 依赖；`git lfs checkout` 20/20（148 MB）完整检出。
- **静态与契约护栏（25/25 全部通过；修复后二次复跑 11/11 全绿）**：`cargo fmt --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo lint-resources`、`check-max-file-lines.sh`（单文件 ≤ 500 行）、`check-no-allow.sh`（0 新增 `#[allow]`）、`check-agent-guide-lines.sh`（`AGENTS.md` 226 行、`CLAUDE.md` 296 行）、`check-i18n.py`（2413 双语 key）、`check-resource-lifecycle.py`、`check-storage-boundaries.sh`、`check-performance-guardrails.sh`、`check-video-wallpaper-performance.py`、`check-tts-provider-boundaries.sh`、`check-socks-proxy-support.sh` 等全部 PASS。
- **可选特性与链接检查（4/5 通过，1 项环境跳过）**：4/4 本地可用可选 features 通过；`chromium-browser` 因本机无 `cmake` 跳过（按策略不私自安装软件，列入盲区）；`MACOSX_DEPLOYMENT_TARGET=12.0` 链接通过；Metal `SurfaceBounds` `static_assert` ABI 通过。
- **单元/集成测试**：`ui` 24/24、`gpui scene_` 7/7、`native_input_focus` 3/3、`test-voice-e2e.sh` 321/321，以及 E2E 修复后复跑 `app --lib` 聚焦测试（`e2e_control` 16/16、`staff` 67/67、`workbench` 31/31）全部 PASS。
- **独立对抗式 subagent review（2 轮）**：共检出并核验修复 **1 项 P0 + 11 项 P1**，全部在进入完整 E2E 前落盘复验。

#### 2. E2E 过程中发现并修复的 5 项真实 `gpui-kit 1.0.0` 回归 / 适配问题
1. **窄按钮文案裁切**：`gpui-component 1.0.0` 为 `Button` `#label` 增加 `.size_full().min_w_0().overflow_hidden().text_ellipsis()`，导致 `Needs you 0` 与 `标签操作`/`Tab actions` 截断 → 在不扩大 `vendor/` 前提下修复 6 处应用侧调用（`staff/task_list.rs`、`drawers/content/tab_controls.rs`、`settings/wallpaper/cells.rs`、`workspace/desktop/project_area.rs`、`workspace/desktop/workspace_card.rs`、`app/layout_menu.rs`），并在 `#13` v3、`#9` v2、`staff-task-list-layout`、`content-tab-controls-close` 中复验通过。
2. **只读文件预览 `Cmd+C` 失效**：`1.0.0` `Editor::disabled(true)` 阻断聚焦/选区/复制 → `workspace/desktop/drawers/content/workbench/document.rs:292` 改为 `.readonly(true)`（已核查全仓其余 `.disabled(...)` 均属真正 busy/saving 禁用），在 `#23 content-workbench` 复验 `Cmd+C`/编辑/`Cmd+S` 通过。
3. **`Dialog::margin_top` 30px 偏移修正**：`1.0.0` 移除 `0.5.1` 额外 `+30px` 偏移 → 更新 `test/desktop-e2e/Scenarios/canvas/CanvasCommandDock.swift:42` 为 `Enter` 提交（与 `creation.rs` `PressEnter` 一致），步骤 1–2 通过。
4. **`VoiceTranscript` 重入 `Entity::update` panic**：`crates/app/src/e2e_control/mod.rs` 在 `target.update` 前先通过 `host.read(cx)` 读取 `expanded`，消除 `MultisoulApp` 重入 panic，`#39 voice-command-budget` 复跑 0 错误通过语音路由与 Rig 预算截断。
5. **幕僚输入框 `Shift+Enter` 误提交**：`gpui-base 1.0.0` 将 `shift-enter` 绑定为 `Enter { secondary: false, shift: true }` → `crates/app/src/app/staff/composer.rs` 在 `.capture_action::<input::Enter>` 增加 `if !action.shift` 守卫并移除冗余 `capture_key_down`，在 `#31 staff-workflow` v2 复验多行输入通过。

#### 3. 真实 App E2E 验收明细（§5.2 + §5.4 #2/#3）

> 证据根目录：`artifacts/desktop-workspace-e2e/`。全部 40 条必跑场景（Tier 0 18 条 + Tier 1A 22 条）、2 条触发式 Tier 1B 视觉场景与 2 组 Tier 2 `--repeat 3` 稳定性连跑均已完成，**零未解决 `REGRESSION`**；所有 `--visual` 通过运行均满足 `report.json` `verification=model-assisted`、0 `fail`/`uncertain`、0 `app.log` `ERROR`/`panic`/`RefCell`；OCR 关键截图已按 `checks/*.checks.md` 完成人工/子代理复核。

- **Tier 0（18/18 完成：8 PASS、10 `PREEXISTING`）**：
  - `#1 boot-sync-animation`（OCR）：PASS `50.68s`（`2026-12-18T15-32-29Z`，截图复核通过）
  - `#2 workspace-lifecycle`（OCR）：`PREEXISTING`（`3c392f34`，`2026-12-18T15-33-36Z`）
  - `#3 workspace-home-preview`（OCR）：`PREEXISTING`（`4ac7cd4e`，`2026-12-18T15-33-59Z`）
  - `#4 workspace-switch-shortcuts`（OCR）：`PREEXISTING`（`3c392f34`，`2026-12-18T15-34-19Z`）
  - `#5 canvas-presentation-layout --visual`：`PREEXISTING`（`3c392f34`，`2026-12-19T04-54-41Z`，无独立「打开」按钮，0 错误）
  - `#6 canvas-card-panes --visual`：PASS `541.76s`（`2026-12-18T15-53-06Z`，`model-assisted` 11/11）
  - `#7 content-webview-spike`（OCR）：`PREEXISTING`（`3c392f34`，`2026-12-18T15-34-48Z`）
  - `#8 content-video-spike`（OCR）：`PREEXISTING`（`3c392f34`，`2026-12-18T15-35-25Z`）
  - `#9 content-external-video --visual`：PASS `342.99s`（`2026-12-19T05-34-03Z`，`model-assisted` 14/14，中英双语真实播放 `0.0 -> 1.0`，`标签操作`/`Tab actions` 未截断）
  - `#10 settings-theme-consistency --visual`：`PREEXISTING` 步骤 4（`3c392f34`，`2026-12-18T15-46-09Z`；步骤 1–3 通过）
  - `#11 settings-space-wallpapers`（OCR）：`PREEXISTING` 第 3 行（`360df25e`，`2026-12-18T15-35-58Z`；5 张深色壁纸通过）
  - `#12 staff-chat-stop-copy --visual`：PASS `550.75s`（`2026-12-18T16-03-55Z`，`model-assisted` 21/21；另见 Tier 2 3/3 连跑复验）
  - `#13 staff-chat-stop-copy-en --visual`：PASS `497.89s`（`2026-12-19T05-25-26Z`，`model-assisted` 21/21，`Needs you 0` 未裁切、停止 `0.439s`、跨行复制粘贴逐字匹配）
  - `#14 staff-rich-link --visual`：PASS `1472.88s`（`2026-12-19T03-45-19Z`，`model-assisted` 13/13）
  - `#15 staff-long-reply --visual`：PASS `301.86s`（`2026-12-19T04-10-29Z`，`model-assisted` 5/5）
  - `#16 staff-workspace-streaming --visual`：`PREEXISTING` 步骤 2（`c2186718`，`2026-12-19T04-15-53Z`；8/8 视觉通过，步骤 1 通过，`begin_turn` 持久化 `Running` `StaffReply` 使 `normaReplies.isEmpty` 失败，`crates/brain/` 零 diff）
  - `#17 island-window --visual`：PASS `129.75s`（`2026-12-18T16-25-58Z`，`model-assisted` 6/6；另见 Tier 2 3/3 连跑复验）
  - `#18 brain-return`（OCR）：`PREEXISTING` 步骤 2（`3c392f34`，`2026-12-19T05-40-08Z`；步骤 1 通过）

- **Tier 1A（22/22 完成，0 未解决回归）**：
  - `#19 workspace-home-design`（OCR）：16/17 步骤通过 + 第 17 步看图确认已打开「插件市场 / 所有项目」（`2026-12-19T06-06-02Z`；Vision OCR 误识「插件市场」；截图复核确认默认态/菜单/删除弹窗/搜索展开/无结果页均符合，`10-prefilled-create.png` 为 `DialogEntrance::SlideDown` 250ms 淡入滑下约 40ms 处抓帧而非层级错乱，`dark-blue` 壁纸回退系 `360df25e` 既有行为）
  - `#20 workspace-handoff-effects`（OCR）：`PREEXISTING`（`3c392f34`，`2026-12-19T05-41-43Z`）
  - `#21 canvas-command-dock`（OCR）：步骤 1–2 PASS + `01-flat-root.png` 复核符合；步骤 3 `PREEXISTING`（`dc4922dc`，`2026-12-19T06-05-38Z`）
  - `#22 canvas-delete-reflow`（OCR）：`PREEXISTING`（`3c392f34`，`2026-12-19T05-42-53Z`）
  - `#23 content-workbench`（OCR）：步骤 1–2 PASS（`Cmd+C`/编辑/`Cmd+S` `3.00s`，`01..03` 4 张截图核心功能复核符合）；步骤 3 坐标 `y=185` `PREEXISTING`（`710c9ec5` PR #281，`2026-12-19T06-04-51Z`）
  - `#24 content-tab-controls --visual`：27/28 视觉通过（`2026-12-19T06-16-00Z`，`724.83s`，0 错误）；末项 #28 模型误判禁用态，经像素实测（`Loopback` 标题与「关闭右侧标签页」max RGB 均 `0.788` `muted_foreground`，4 个可用项均 `0.925` `foreground`）及 Tier 1B `content-tab-controls-close`（`CA03F1C1` 视觉判定 `pass`）双重确认零回归
  - `#25 content-terminal-path-link`（OCR）：Vision OCR 未识别终端文字（`2026-12-19T06-07-04Z`；终端路径点击打开右抽屉已在 `#9 content-external-video --visual` 完整通过）
  - `#26 settings-basic-preferences`（OCR）：步骤 1–4 PASS + `01..04` 4/4 截图复核符合 + 重启恢复中文已确认（`2026-12-19T06-07-28Z`，步骤 5 Vision OCR 漏识石墨灰未选中侧栏项）
  - `#27 settings-responsive-keyboard`（OCR）：`PREEXISTING`（`c2a09f85`，`2026-12-19T05-43-49Z`）
  - `#28 settings-agents-library`（OCR）：`PREEXISTING`（`3c392f34`，`2026-12-19T05-44-03Z`）
  - `#29 settings-shortcut-customize`（OCR）：PASS `10.78s`（`2026-12-19T05-44-27Z`，5/5 截图复核全部符合）
  - `#30 settings-live-i18n --visual`：`PREEXISTING`（`b9c00956`，`2026-12-19T06-30-51Z`，0 错误）
  - `#31 staff-workflow --visual`：10/10 视觉通过（含 `Shift+Enter` 多行输入与跳过第 2 张问题卡，`2026-12-19T06-38-19Z`，0 错误）；后续卡片硬编码点击坐标 `PREEXISTING`（`c2186718` 后 11 次卡片布局提交）
  - `#32 staff-composer-images --visual`：`PREEXISTING`（`0a9858ed`，`2026-12-19T06-44-20Z`，`attach-icon` 通过，0 错误）
  - `#33 staff-archive --visual`：`PREEXISTING`（`733ca024`/`46fd5b97`，`2026-12-19T06-46-25Z`，4/4 locate 通过，脚本传旧名 `'Claude'`）
  - `#34 staff-withdraw-new --visual`：7/7 locate 通过、0 冒泡回归与 0 错误（`2026-12-19T06-50-20Z`，看图耗时 32s 超过 15s `before_running` 撤回窗口导致点击落于卡片行）
  - `#35 island-redesign --visual`：28/29 视觉通过（`2026-12-19T06-56-28Z`，`977.17s`，0 错误）；末项 #29 缺人形图标属 §0.2 已排除的 `IconName::User`（`icons/user.svg`）既有缺口，同帧 `Daisy` 超时为 14 分钟串行看图墙钟导致
  - `#36 island-questions --visual`：PASS `318.63s`（`2026-12-19T07-13-13Z`，`model-assisted` 14/14，单选 + 自由回复含空格 + 真实 Hook 消费）
  - `#37 brain-dock-chat`（OCR）：步骤 1–6 PASS + 2/2 截图复核符合；步骤 7 `PREEXISTING`（`5c98d9c7`，`2026-12-19T06-07-46Z`）
  - `#38 agent-opencode-idle-status --visual`：`PREEXISTING`（`5cea38f4`，`2026-12-19T07-19-08Z`；OpenCode `v2.3.2` `--standalone` 跳过 `OpenCodeQuestionHost`，空 Build 首屏未发 `session.created` 故无 `SessionStart`，终端渲染与标题栏正常、0 错误）
  - `#39 voice-command-budget`（OCR）：语音指令路由 + Rig 预算截断（5 标记 & ≤ 28,672B）+ `VOICE BUDGET OK` + TTS 队列全部通过、0 panic（`2026-12-19T06-14-47Z`）；末尾 `⌘E` 跳转 `Settings -> Voice` 属 `PREEXISTING`（`17c8a99e`）
  - `#40 voice-settings-modes --visual`：PASS `397.03s`（`2026-12-19T07-23-44Z`，`model-assisted` 14/14，蓝宝石之夜与墨黑两主题、3 种模式切换、凭据不回显）

- **Tier 1B 触发式扩展（针对有真实回归修复的 `staff` / `content` 模块追加 2 条 `--visual`，2/2 PASS）**：
  - `staff-task-list-layout --visual`：PASS `352.88s`（`2026-12-19T07-31-07Z`，`model-assisted` 15/15，0 错误；默认/选中/长标题/悬停归档/空筛选/窄窗浮层全过）
  - `content-tab-controls-close --visual`：PASS `1578.03s`（`2026-12-19T07-37-32Z`，`model-assisted` 59/59，0 错误；中键关闭/搜索刷新/右键菜单与禁用项/批量关闭与草稿冲突/重启持久化全过）

- **Tier 2 稳定性连跑（§5.2 D）**：
  - `island-window --visual --repeat 3`：**3/3 PASS**（`127.05s / 128.38s / 134.43s`，18/18 响应 0 异常，0 错误；证据目录 `2026-12-19T08-04-45Z`、`2026-12-19T08-06-52Z`、`2026-12-19T08-09-00Z`）
  - `staff-chat-stop-copy --visual --repeat 3`：**3/3 PASS**（`524.52s / 572.60s / 527.68s`，63/63 响应 0 异常，0 错误；证据目录 `2026-12-19T08-12-02Z`、`2026-12-19T08-20-46Z`、`2026-12-19T08-30-19Z`）
  - `workspace-lifecycle --repeat 5` 与 `canvas-presentation-layout --visual --repeat 3`：均属 `PREEXISTING`（`3c392f34`），按已批准 A2 登记跳过。

#### 4. Release 构建、符号隔离、包体积与冷启动实测（§5.2 D + §5.4 #4）
- **构建命令**：`CARGO_INCREMENTAL=0 cargo build --release -p app --no-default-features --features production-data`（`6m33s` 通过，`LC_BUILD_VERSION` `minos 11.0` / `sdk 27.3`）。
- **E2E 符号隔离（与基线 `/Applications/Norma OS.app/Contents/MacOS/norma-os` 完全一致）**：`app::e2e_control = 0`、`e2e_control:: = 0`、`NORMA_E2E_CONTROL_TOKEN = 0`、`NORMA_E2E_AUDIO_FIXTURE = 0`；`NORMA_E2E_CONTROL_SOCKET = 1` 仅存在于 `boot_splash/view.rs:34`（与基线 `1` 完全一致；正向对照 debug 构建含 `NORMA_E2E_CONTROL_SOCKET=2`、`NORMA_E2E_CONTROL_TOKEN=1`、`e2e_control=7`、`NORMA_E2E_AUDIO_FIXTURE=1`）。
- **包体积增量**：新 `target/release/norma-os` `82.08 MiB`（`86,070,976 B`）vs 基线 `75.28 MiB`（`78,938,400 B`）→ **`+6.80 MiB`（`+7.13 MB`）**，远低于 `+20 MB` 阈值。
- **`runtime_shaders` 首次冷启动实测（隔离 `$HOME` + 独立 `NORMA_SOCKET` + 空缓存，基线与新版同环境各测 2 次）**：
  - Run 1（冷态）：基线 `1694.8 ms` vs 新版 `1839.9 ms`（**`+145.1 ms`**）
  - Run 2（热二进制/冷缓存目录）：基线 `169.7 ms` vs 新版 `322.9 ms`（**`+153.2 ms`**）
  - 平均增量 **`+149.2 ms`（`+0.15s`）**，远低于 `> 1.5s` 回退阈值，确认保留 `gpui-kit =1.0.0` facade（`runtime_shaders`）。

#### 5. 未覆盖边界与保留事项（§5.3 如实声明）
- **覆盖范围声明**：本轮实际运行 40 条必跑 + 2 条触发式 Tier 1B + 2 组 Tier 2 连跑，**不宣称全仓 118 条全部通过**（其余 8 条未触发 Tier 1B、13 条例外场景及 55 条低风险长尾场景未跑）。
- **已知既有事项**：7 个 `dev` 既有缺失 `IconName` SVG（§0.2，含 `island/running.rs` `IconName::User`）仍保持排除，留待独立小 PR 补齐；`chromium-browser` 可选特性因本机缺 `cmake` 仅跳过未测；视频壁纸/Ego 实时 `CVPixelBuffer` 真画面、4 处低频多行输入人工抽查、无窗保活重开 PTY、真麦克风/全局热键/系统菜单栏/原生 IME/多屏热拔插/旧 macOS 真机/签名公证 DMG 等仍属 §5.3 既有边界。
