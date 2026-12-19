//! Re-present retained paint commands without rerunning content layout or reading pixels back.
use crate::{
    Bounds, ContentMask, Point, ScaledPixels, TransformationMatrix,
    scene::{PaintedPath, Primitive},
    scene_transform::SceneTransform,
};

#[derive(Clone, Debug)]
pub(crate) struct ScenePlacement {
    pub transform: SceneTransform,
    pub scale_factor: f32,
}

fn conjugate_matrix(
    scale: f32,
    offset: Point<ScaledPixels>,
    matrix: &mut TransformationMatrix,
) {
    // New bounds already contain A. Conjugate the glyph/SVG matrix T as
    // A*T*A^-1, preserving rotation and translation without scaling twice.
    let [x, y] = [offset.x.0, offset.y.0];
    matrix.translation = [
        scale * matrix.translation[0] + x
            - matrix.rotation_scale[0][0] * x
            - matrix.rotation_scale[0][1] * y,
        scale * matrix.translation[1] + y
            - matrix.rotation_scale[1][0] * x
            - matrix.rotation_scale[1][1] * y,
    ];
}

impl ScenePlacement {
    pub(crate) fn apply_animation(
        &self,
        matrix: &mut TransformationMatrix,
        base_color: crate::Hsla,
        alpha: f32,
    ) -> crate::Hsla {
        let transform = self.transform.resolve();
        let offset = transform.offset.scale(self.scale_factor);
        conjugate_matrix(transform.scale, offset, matrix);
        base_color.opacity(alpha * transform.opacity)
    }

    pub(crate) fn primitive(&self, primitive: &mut Primitive) {
        let transform = self.transform.resolve();
        let scale = transform.scale;
        let opacity = transform.opacity;
        let offset = transform.offset.scale(self.scale_factor);
        let point = |point: Point<ScaledPixels>| point * scale + offset;
        let bounds = |bounds: Bounds<ScaledPixels>| {
            Bounds::new(point(bounds.origin), bounds.size.map(|v| v * scale))
        };
        let mask = |mask: &ContentMask<ScaledPixels>| ContentMask {
            bounds: bounds(mask.bounds).intersect(&transform.clip.scale(self.scale_factor)),
        };
        let conjugate_matrix = |matrix: &mut TransformationMatrix| {
            conjugate_matrix(scale, offset, matrix);
        };
        match primitive {
            Primitive::Quad(quad) => {
                quad.background = quad.background.opacity(opacity);
                quad.border_color = quad.border_color.opacity(opacity);
                quad.bounds = bounds(quad.bounds);
                quad.content_mask = mask(&quad.content_mask);
                quad.corner_radii = quad.corner_radii.map(|v| *v * scale);
                quad.border_widths = quad.border_widths.map(|v| *v * scale);
            }
            Primitive::Shadow(shadow) => {
                shadow.color = shadow.color.opacity(opacity);
                shadow.bounds = bounds(shadow.bounds);
                shadow.content_mask = mask(&shadow.content_mask);
                shadow.corner_radii = shadow.corner_radii.map(|v| *v * scale);
                shadow.blur_radius *= scale;
                shadow.shape_bounds = bounds(shadow.shape_bounds);
                shadow.shape_corner_radii = shadow.shape_corner_radii.map(|v| *v * scale);
            }
            Primitive::Underline(underline) => {
                underline.color = underline.color.opacity(opacity);
                underline.bounds = bounds(underline.bounds);
                underline.content_mask = mask(&underline.content_mask);
                underline.thickness *= scale;
            }
            Primitive::MonochromeSprite(sprite) => {
                sprite.color = sprite.color.opacity(opacity);
                sprite.bounds = bounds(sprite.bounds);
                sprite.content_mask = mask(&sprite.content_mask);
                conjugate_matrix(&mut sprite.transformation);
            }
            Primitive::SubpixelSprite(sprite) => {
                sprite.color = sprite.color.opacity(opacity);
                sprite.bounds = bounds(sprite.bounds);
                sprite.content_mask = mask(&sprite.content_mask);
                conjugate_matrix(&mut sprite.transformation);
            }
            Primitive::PolychromeSprite(sprite) => {
                sprite.opacity *= opacity;
                sprite.bounds = bounds(sprite.bounds);
                sprite.content_mask = mask(&sprite.content_mask);
                sprite.corner_radii = sprite.corner_radii.map(|v| *v * scale);
            }
            Primitive::Path(painted) => {
                if let Some(source) = painted.source.take() {
                    let (path, local_mask, color) = &*source;
                    let transformed_path = path.transformed(scale, transform.offset);
                    let transformed_mask = ContentMask {
                        bounds: transform.bounds(local_mask.bounds).intersect(&transform.clip),
                    };
                    *painted = PaintedPath::new(
                        transformed_path,
                        self.scale_factor,
                        transformed_mask,
                        color.opacity(opacity),
                    );
                }
            }
            Primitive::Surface(surface) => {
                surface.opacity *= opacity;
                surface.bounds = bounds(surface.bounds);
                surface.content_mask = mask(&surface.content_mask);
            }
            Primitive::NativeView(native_view) => {
                native_view.bounds = bounds(native_view.bounds);
                native_view.content_mask = mask(&native_view.content_mask);
            }
        }
    }
}
