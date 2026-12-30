//! 知识地图底层 `canvas` 绘制原语：点阵背景、跨层外侧绕行贝塞尔曲线、虚线边、切线箭头与迷雾斜纹带。

use super::knowledge_map_layout::{LocalRect, FIT_MIN_SCALE};
use gpui::{point, px, rgba, Bounds, PathBuilder, Pixels, Point, Window};

#[derive(Clone, Copy)]
pub(super) struct EdgePaint {
    pub from: LocalRect,
    pub to: LocalRect,
    pub layer_span: usize,
    pub lane_x: f32,
    pub canvas_h: f32,
    pub scale: f32,
    pub color: u32,
    pub width: f32,
    pub dashed: bool,
    pub target_slot_offset: f32,
}

/// Route longer dependencies outside shorter ones. Disjoint spans can reuse a lane.
pub(super) fn route_vertical_edges(edges: &mut [EdgePaint], width: f32, scale: f32) {
    let mid = width * 0.5;
    for left in [true, false] {
        let mut side: Vec<_> = edges
            .iter_mut()
            .filter(|edge| {
                if edge.layer_span < 2 {
                    return false;
                }
                let on_left = [edge.from.center_x(), edge.to.center_x()]
                    .into_iter()
                    .find(|x| (x - mid).abs() > 8.0 * scale)
                    .map_or(!edge.dashed, |x| x < mid);
                on_left == left
            })
            .collect();
        side.sort_by_key(|edge| std::cmp::Reverse(edge.layer_span));
        let mut lanes: Vec<Vec<(f32, f32)>> = Vec::new();
        for edge in &mut side {
            let start = edge.from.bottom();
            let end = edge.to.y;
            let slot = lanes
                .iter()
                .position(|lane| lane.iter().all(|&(a, b)| end <= a || start >= b))
                .unwrap_or(lanes.len());
            if slot == lanes.len() {
                lanes.push(Vec::new());
            }
            lanes[slot].push((start, end));
            edge.lane_x = slot as f32;
        }
        let gap = (16. / (lanes.len().saturating_sub(1).max(1) as f32)).min(9.);
        for edge in side {
            let inset = (5. + edge.lane_x * gap) * scale;
            edge.lane_x = if left { inset } else { width - inset };
        }
    }
}

pub(super) fn paint_dot_grid(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    offset_x: f32,
    offset_y: f32,
    color: u32,
) {
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    let step = 20.0_f32;
    let start_x = offset_x.rem_euclid(step);
    let start_y = offset_y.rem_euclid(step);
    let mut y = start_y;
    while y < h {
        let mut x = start_x;
        while x < w {
            window.paint_quad(gpui::fill(
                Bounds::new(
                    point(bounds.origin.x + px(x), bounds.origin.y + px(y)),
                    gpui::size(px(1.5), px(1.5)),
                ),
                rgba(color),
            ));
            x += step;
        }
        y += step;
    }
}

pub(super) fn paint_bezier_edge(
    window: &mut Window,
    origin: Point<Pixels>,
    edge: EdgePaint,
    horizontal: bool,
) {
    let s = edge.scale.clamp(FIT_MIN_SCALE, 1.25);
    let p = |x: f32, y: f32| point(origin.x + px(x), origin.y + px(y));
    let mut stroke = PathBuilder::stroke(px(edge.width));
    let (end, tangent) = if edge.layer_span >= 2 && horizontal {
        let top_lane = edge.from.center_y() <= edge.canvas_h * 0.5;
        let lane_y = if top_lane {
            34.0 * s
        } else {
            edge.canvas_h - 10.0 * s
        };
        let sx = edge.from.right();
        let sy = edge.from.center_y();
        let ex = edge.to.x;
        let ey = if top_lane {
            edge.to.y + 18.0 * s
        } else {
            edge.to.bottom() - 18.0 * s
        };
        let turn_x1 = sx + 44.0 * s;
        let turn_x2 = (ex - 44.0 * s).max(turn_x1);
        stroke.move_to(p(sx, sy));
        stroke.cubic_bezier_to(
            p(turn_x1, lane_y),
            p(sx + 24.0 * s, sy),
            p(turn_x1 - 18.0 * s, lane_y),
        );
        if turn_x2 > turn_x1 {
            stroke.line_to(p(turn_x2, lane_y));
        }
        stroke.cubic_bezier_to(
            p(ex, ey),
            p(turn_x2 + 18.0 * s, lane_y),
            p(ex - 24.0 * s, ey),
        );
        (p(ex, ey), (1.0_f32, 0.0_f32))
    } else if edge.layer_span >= 2 {
        let lane_x = edge.lane_x;
        let left_lane = lane_x < edge.from.center_x();
        let sx = if left_lane {
            edge.from.x + 28.0 * s
        } else {
            edge.from.right() - 28.0 * s
        };
        let sy = edge.from.bottom();
        let ex = if left_lane {
            edge.to.x + 28.0 * s
        } else {
            edge.to.right() - 28.0 * s
        };
        let ey = edge.to.y;
        let turn_y1 = sy + 18.0 * s;
        let turn_y2 = (ey - 18.0 * s).max(turn_y1);
        let end = p(ex, ey);
        if edge.dashed {
            paint_dashed_cubic(
                window,
                p(sx, sy),
                p(sx, sy + 11.0 * s),
                p(lane_x, sy + 4.0 * s),
                p(lane_x, turn_y1),
                edge,
            );
            if turn_y2 > turn_y1 {
                paint_dashed_line(window, p(lane_x, turn_y1), p(lane_x, turn_y2), edge);
            }
            paint_dashed_cubic(
                window,
                p(lane_x, turn_y2),
                p(lane_x, ey - 4.0 * s),
                p(ex, ey - 11.0 * s),
                end,
                edge,
            );
            return paint_arrowhead(window, end, (0.0, 1.0), edge.color);
        }
        stroke.move_to(p(sx, sy));
        stroke.cubic_bezier_to(
            p(lane_x, turn_y1),
            p(sx, sy + 11.0 * s),
            p(lane_x, sy + 4.0 * s),
        );
        if turn_y2 > turn_y1 {
            stroke.line_to(p(lane_x, turn_y2));
        }
        stroke.cubic_bezier_to(end, p(lane_x, ey - 4.0 * s), p(ex, ey - 11.0 * s));
        (end, (0.0_f32, 1.0_f32))
    } else if horizontal {
        let sx = edge.from.right();
        let sy = edge.from.center_y();
        let ex = edge.to.x;
        let ey = (edge.to.center_y() + edge.target_slot_offset)
            .clamp(edge.to.y + 14.0, edge.to.bottom() - 14.0);
        let dx = ((ex - sx).abs() * 0.45).max(20.0);
        let end = p(ex, ey);
        if edge.dashed {
            paint_dashed_cubic(window, p(sx, sy), p(sx + dx, sy), p(ex - dx, ey), end, edge);
            return paint_arrowhead(window, end, (1.0, 0.0), edge.color);
        }
        stroke.move_to(p(sx, sy));
        stroke.cubic_bezier_to(end, p(sx + dx, sy), p(ex - dx, ey));
        (end, (1.0_f32, 0.0_f32))
    } else {
        let sx = edge.from.center_x();
        let sy = edge.from.bottom();
        let ex = (edge.to.center_x() + edge.target_slot_offset)
            .clamp(edge.to.x + 18.0, edge.to.right() - 18.0);
        let ey = edge.to.y;
        let dy = ((ey - sy).abs() * 0.5).max(16.0);
        let end = p(ex, ey);
        if edge.dashed {
            paint_dashed_cubic(window, p(sx, sy), p(sx, sy + dy), p(ex, ey - dy), end, edge);
            return paint_arrowhead(window, end, (0.0, 1.0), edge.color);
        }
        stroke.move_to(p(sx, sy));
        stroke.cubic_bezier_to(end, p(sx, sy + dy), p(ex, ey - dy));
        (end, (0.0_f32, 1.0_f32))
    };
    if let Ok(path) = stroke.build() {
        window.paint_path(path, rgba(edge.color));
    }
    paint_arrowhead(window, end, tangent, edge.color);
}

fn paint_dashed_line(
    window: &mut Window,
    start: Point<Pixels>,
    end: Point<Pixels>,
    edge: EdgePaint,
) {
    let dx = f32::from(end.x) - f32::from(start.x);
    let dy = f32::from(end.y) - f32::from(start.y);
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let segs = ((len / 9.0).ceil() as usize).max(2);
    for i in (0..segs).step_by(2) {
        let t0 = i as f32 / segs as f32;
        let t1 = ((i + 1) as f32 / segs as f32).min(1.0);
        let a = point(
            px(f32::from(start.x) + dx * t0),
            px(f32::from(start.y) + dy * t0),
        );
        let b = point(
            px(f32::from(start.x) + dx * t1),
            px(f32::from(start.y) + dy * t1),
        );
        let mut s = PathBuilder::stroke(px(edge.width));
        s.move_to(a);
        s.line_to(b);
        if let Ok(path) = s.build() {
            window.paint_path(path, rgba(edge.color));
        }
    }
}

fn paint_dashed_cubic(
    window: &mut Window,
    p0: Point<Pixels>,
    p1: Point<Pixels>,
    p2: Point<Pixels>,
    p3: Point<Pixels>,
    edge: EdgePaint,
) {
    let eval = |t: f32| -> Point<Pixels> {
        let u = 1.0 - t;
        let x = u * u * u * f32::from(p0.x)
            + 3.0 * u * u * t * f32::from(p1.x)
            + 3.0 * u * t * t * f32::from(p2.x)
            + t * t * t * f32::from(p3.x);
        let y = u * u * u * f32::from(p0.y)
            + 3.0 * u * u * t * f32::from(p1.y)
            + 3.0 * u * t * t * f32::from(p2.y)
            + t * t * t * f32::from(p3.y);
        point(px(x), px(y))
    };
    let segs = 12usize;
    for i in (0..segs).step_by(2) {
        let a = eval(i as f32 / segs as f32);
        let b = eval((i + 1) as f32 / segs as f32);
        let mut s = PathBuilder::stroke(px(edge.width));
        s.move_to(a);
        s.line_to(b);
        if let Ok(path) = s.build() {
            window.paint_path(path, rgba(edge.color));
        }
    }
}

fn paint_arrowhead(window: &mut Window, end: Point<Pixels>, tangent: (f32, f32), color: u32) {
    let (arrow, half) = (6.0_f32, 3.5_f32);
    let (tx, ty) = tangent;
    let (nx, ny) = (-ty, tx);
    let base_x = f32::from(end.x) - tx * arrow;
    let base_y = f32::from(end.y) - ty * arrow;
    let mut head = PathBuilder::fill();
    head.add_polygon(
        &[
            end,
            point(px(base_x + nx * half), px(base_y + ny * half)),
            point(px(base_x - nx * half), px(base_y - ny * half)),
        ],
        true,
    );
    if let Ok(path) = head.build() {
        window.paint_path(path, rgba(color));
    }
}

pub(super) fn paint_fog_stripes(
    window: &mut Window,
    origin: Point<Pixels>,
    rect: LocalRect,
    color: u32,
) {
    if rect.w <= 1.0 || rect.h <= 1.0 {
        return;
    }
    let step = 14.0_f32;
    let span = rect.w + rect.h;
    let mut d = step;
    while d < span {
        let x0 = rect.x + (d - rect.h).max(0.0);
        let y0 = rect.y + d.min(rect.h);
        let x1 = rect.x + d.min(rect.w);
        let y1 = rect.y + (d - rect.w).max(0.0);
        let mut line = PathBuilder::stroke(px(4.5));
        line.move_to(point(origin.x + px(x0), origin.y + px(y0)));
        line.line_to(point(origin.x + px(x1), origin.y + px(y1)));
        if let Ok(path) = line.build() {
            window.paint_path(path, rgba(color));
        }
        d += step;
    }
}
