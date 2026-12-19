# GPUI Kit / Component（Longbridge）

Norma OS 的 GUI 控件优先使用 [gpui-kit](https://github.com/longbridge/gpui-kit)（`ui::component` / `ui::base`），非必要不要用裸 `div()` / 自绘控件重复造轮子。

## 与 GPUI 的关系

| 层 | Crate | 职责 |
|----|-------|------|
| 框架 | `gpui =0.3.0` | 窗口、渲染、布局、事件、`div()` 原语 |
| 门面 | `gpui-kit =1.0.0` | `gpui-pre`（`gpui_platform`）+ `gpui-base` + `gpui-component` 统一入口 |
| 基础/组件层 | `ui::base` / `ui::component` | `Input` / `Textarea` / `Editor`、`Button`、`Dialog`、`TextView`、`SelectableText` 等 |

本仓库钉死 crates.io 的 `gpui =0.3.0` 与 `gpui-kit =1.0.0`（`default-features = false, features = ["gpui-pre", "component"]`），并通过 `[patch.crates-io]` 维护极小 vendor 补丁（`vendor/gpui-0.3.0`、`vendor/gpui_platform_apple-0.3.0`、`vendor/gpui-component-1.0.0`，详见各自 `NORMA_PATCH.md`）。**不要**切到 `gpui-fast` 或 Zed git 版 `gpui`。

## 接入约定

1. 桌面入口使用 `ui::application()` 构造 `gpui::Application`，并在启动时调用 `ui::init_components(cx)`（幂等，内部调用 `gpui_kit::init(cx)`）。
2. 在 `crates/app` / `crates/ui` 写 GUI 时：
   - 优先：`use ui::component::button::Button;`、`ui::component::input::{Input, Textarea, Editor}`、`ui::base::SelectableText`
   - 其次：本地 `gpui-*` skills + 现有样式
   - 仅当组件库没有对应能力、或与画布/终端等域渲染强耦合时，才用 GPUI 原语自建
3. **1.0 关键语义差异**：
   - `InputBaseState::set_value` **不再**发射 `InputEvent::Change`（且清空 undo）；需要触发 `Change` 并记入 undo 时使用 `replace_all`。
   - `Dialog` / `Notification` / `Sheet` 由 `Root` 插件（`WindowStateHost`）自动挂载，不再手动调用 `Root::render_dialog_layer`；表单若设 `.keyboard(false)`，切勿在内层再挂 `.key_context("Dialog")`。
   - `TextView` 使用 `TextView::markdown(...).on_link_click(...)` 注册链接点击回调；纯文本使用 `ui::base::SelectableText`。
   - 修改组件主题必须通过 `component::Theme::update(cx, ...)` 并同步 `button_primary*` / `button_secondary*`（直接 `global_mut` 不会 reconcile `tokens` 或同步 `gpui-base`）。
   - `crates/ui` 与 `gpui-component` 各自持有 `rust-i18n` 3.x / 4.x 实例，`Locale::apply()` 须同时调用两者 `set_locale`。
   - `Input` / `Textarea` / `Editor` 的 `.disabled(true)` 会彻底禁用聚焦、选区与复制；只读但需支持选区与 `Cmd+C` 的预览视图（如文件工作台）必须使用 `.readonly(true)`。
   - `Button` 内部 `#label` 容器默认启用 `size_full().min_w_0().overflow_hidden()` 且 `.label()` 带 `text_ellipsis()`；窄固定宽或单字符 `.label(...)` 按钮须显式 `.p_0()` 或 `.w_auto().min_w(...)` 避免被内边距裁切。
   - `Dialog` 按 `margin_top` 精确落位，移除了 `0.5.1` 入场 `slide-down` 动画末态额外下移 `30px` 的偏移。
   - `gpui-base 1.0` 将 `shift-enter` 绑定为 `input::Enter { secondary: false, shift: true }`；在多行 `Textarea` 上 `.capture_action::<input::Enter>` 时须检查 `if !action.shift`，让 `Shift+Enter` 落回内建换行。
4. 图标沿用 `crates/app` 既有内嵌 SVG（不启用 `gpui-kit-assets/bundled`）。

## 文档

- 仓库与文档：[longbridge/gpui-kit](https://github.com/longbridge/gpui-kit)
