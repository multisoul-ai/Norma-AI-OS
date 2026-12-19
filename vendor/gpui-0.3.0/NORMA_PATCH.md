# Norma OS GPUI 0.3.0 patch

Minimal patch carried forward from `vendor/gpui-0.2.2` during the `gpui 0.3.0` + `gpui-kit 1.0.0` upgrade.

## Upstreamed / removed patches (no longer carried)

- `windowDidBecomeKey:` macOS deadlock (fixed in upstream `gpui_platform_macos 0.3.0`).
- Shared `CVDisplayLink` registry & `build.rs` `dispatch_release` (upstream `gpui_platform_macos 0.3.0` uses `CADisplayLink` on macOS 14+ and a shared `CVDisplayLink` registry on macOS 12–13).
- `Frame.debug_bounds` cached replay (upstream `debug_bounds_records`; we only attach `Option<SceneTransform>` to resolve cached bounds inside scenes).
- Exact `wrap_width` text layout cache match & `truncate_width` + `Cow::Borrowed` (upstream `src/elements/text.rs`).
- Public `DispatchEventResult` (upstream `pub struct`).
- `TextLayout::closest_index_for_position` (only used by removed `vendor/gpui-component-0.5.1`).
- `GPUI_FRAME_TIMINGS` Metal diagnostics (removed per upgrade plan; defer to upstream profiler / `gpui-fps`).

## Carried patches

1. **Fixed-layout `scene()` presentation & replay** (`src/elements/scene.rs`, `src/elements/mod.rs`, `src/gpui.rs`, `src/scene_transform.rs`, `src/scene_transform_paint.rs`, `src/scene.rs`, `src/path_builder.rs`, `src/interactive.rs`, `src/gestures.rs`, `src/platform.rs`, `src/elements/div.rs`, `src/app/test_context.rs`, `src/window.rs`, `src/window/native_view.rs`, `tests/unit/scene_*.rs`):
   - `scene(id, logical_size, child)` presents fixed-layout subtrees with uniform positive scale, translation, clip, and opacity while keeping cached child layout in local coordinates.
   - `PaintedPath` optionally retains `source: Rc<(Path, ContentMask<Pixels>, Background)>` when painted inside a scene and re-bins via `Path::transformed` on replay.
   - `Shadow` transforms `shape_bounds` and `shape_corner_radii`; `SubpixelSprite` and `NativeView` are also transformed (`NativeView` remains opaque, keeps first non-clipped occurrence, and checks outer scene clip).
   - `SpriteAnimation` retains `placement: Option<ScenePlacement>` so animated sprites inside scenes stay conjugated/opacity-scaled and preserve animation indices when clipped.
   - `defer_draw` records `scene_local_bounds` rather than the innermost `content_mask`, preserving `deferred()` escape semantics.
   - `PaintSurface.opacity` carries `Window.element_opacity * scene_opacity` into `gpui_platform_apple` (note: breaks `PaintSurface` construction on unpatched non-Apple platform backends).
   - `PlatformInputHandler` retains `scene_transform` and projects `bounds_for_range`, `selection_bounds_for_range`, `selected_bounds`, `element_bounds`, and inverse-maps `character_index_for_point`.
   - Window-coordinate callers (`TooltipId::is_hovered`, `show_tooltip`, `dispatch_mouse_event`) read raw window `mouse_position`; `Hitbox::is_hovered_at` forward-maps & clips scene-local points.
2. **Native view scene presentation** (`src/scene_native.rs`, `src/window.rs`):
   - `Window::on_scene_presentation` callbacks receive accumulated `ScenePresentation` after frame build (skipped when `cx.mode.skip_drawing()`, including cached replays) and `None` once upon removal (not fired on window drop).
3. **E2E activation & pointer hooks** (`src/window.rs`, gated by `#[cfg(any(debug_assertions, test, feature = "test-support"))]`):
   - `Window::{set_active_for_e2e,set_inactive_for_e2e,set_preserve_mouse_position_for_e2e}` let debug `crates/app/src/e2e_control/` keep focus and synthetic hover across resizes on virtual displays without touching the user's foreground app or physical cursor.
4. **Synchronous window opening & callback deferral** (`src/app.rs`, `src/window.rs`):
   - Exposes `pub fn open_window_sync` (with `if self.quitting` guard); callers must not borrow already-leased entities or windows during `build_root_view`/initial draw.
   - `on_resize` / `on_moved` defer `bounds_changed` to `foreground_executor` if `AppCell` is already borrowed (matching `on_appearance_changed`), and `on_display_changed` dispatches via `foreground_executor`.
5. **Test-only font fixture lazy load** (`src/svg_renderer.rs`):
   - Replaces two `#[cfg(test)]` `include_bytes!("../../../assets/fonts/...")` constants omitted from the published crates.io tarball with `LazyLock<Vec<u8>>` so `scene_` tests compile standalone while font tests still fail loudly without Zed monorepo fonts.
