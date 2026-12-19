# Norma OS `gpui-component 1.0.0` minimal patch

Originally the upgrade plan aimed to remove `vendor/gpui-component` completely, since all 6 legacy `0.5.1` patches were upstreamed. During adversarial code review, an upstream `1.0.0` regression in `src/button/button.rs` was confirmed (`mix_oklab(transparent, 0.2)` scales custom button rest alpha by `0.2`, dropping solid primary custom button contrast to ~1.3:1 across 35 files / 88 sites). This minimal vendor patch preserves exact custom-button fidelity without rewriting 88 call sites and should be dropped once fixed upstream.

## Carried changes (all in `src/button/button.rs`)

1. **Preserve full rest color for `ButtonVariant::Custom`** (line ~1114):
   - Return `colors.color.into()` instead of `colors.color.mix_oklab(cx.theme().transparent, 0.2).into()` (note `Hsla::mix_oklab` computes `self.a * factor + other.a * (1.0 - factor)`, multiplying rest alpha by `0.2`). `outline_background` is left untouched.
2. **Preserve caller-supplied custom border color on hover/active** (lines ~803, ~822):
   - For non-outline `ButtonVariant::Custom`, retain `instance_style.border_color` on `.hover` and `.active` instead of overwriting it with `colors.color`.
3. **Forward `justify_content` / `align_items` / `gap` to the inner `label` flex container** (lines ~852–868):
   - Forward explicit caller overrides from `instance_style` into the inner `h_flex()` (whose `content_style` field is `pub(crate)`), restoring `Button::justify_start()` / `gap()` behavior from `0.5.1`.
