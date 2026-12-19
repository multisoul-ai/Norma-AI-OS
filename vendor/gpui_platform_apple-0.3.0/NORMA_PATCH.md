# Norma OS `gpui_platform_apple` 0.3.0 patch

Minimal patch supporting `PaintSurface.opacity` from `vendor/gpui-0.3.0`:

- `src/metal_renderer.rs`: adds `pub opacity: f32` to `SurfaceBounds` (removes `Eq`), forwards `surface.opacity` for surfaces and `1.0` for `native_views`.
- `src/shaders.metal`: forwards `float opacity` from `SurfaceBounds` through `SurfaceVertexOutput` / `SurfaceFragmentInput` and multiplies `color.a *= input.opacity`.
