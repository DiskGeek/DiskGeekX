//! 矢量图标：用 `Painter` 复刻原型里的内联 SVG（不依赖字体图标，避免缺字）。
//!
//! 坐标均以 16×16（窗口按钮为 10×10）的 viewBox 为准，按目标矩形等比缩放。

use egui::{Color32, Painter, Pos2, Rect, Rounding, Shape, Stroke, Vec2};

use crate::ui::theme;

/// 在 `rect` 内按 `view`（原型 viewBox 边长）缩放坐标。
fn map(rect: Rect, view: f32, x: f32, y: f32) -> Pos2 {
    let s = rect.width() / view;
    egui::pos2(rect.left() + x * s, rect.top() + y * s)
}

fn scale(rect: Rect, view: f32, v: f32) -> f32 {
    v * rect.width() / view
}

fn poly(rect: Rect, view: f32, pts: &[(f32, f32)], fill: Color32) -> Shape {
    Shape::convex_polygon(
        pts.iter().map(|(x, y)| map(rect, view, *x, *y)).collect(),
        fill,
        Stroke::NONE,
    )
}

fn lines(
    rect: Rect,
    view: f32,
    pts: &[(f32, f32)],
    width: f32,
    color: Color32,
    closed: bool,
) -> Shape {
    let mut points: Vec<Pos2> = pts.iter().map(|(x, y)| map(rect, view, *x, *y)).collect();
    if closed {
        points.push(map(rect, view, pts[0].0, pts[0].1));
    }
    Shape::line(points, Stroke::new(scale(rect, view, width), color))
}

/// 标题栏 16×16 logo：圆角方块 + 内部白块。
///
/// 原型为 `linear-gradient(135deg,#2B5797,#1B7A8C)`；egui 无原生渐变，
/// 用两端色的均值纯色近似（已在 `skeleton-diff.md` 记为允许差异）。
///
/// **当前未使用**：原生应用不自绘标题栏设计决策。保留原型对应物以便日后重启方案。
#[allow(dead_code)]
pub fn logo(p: &Painter, rect: Rect) {
    let r = Rect::from_min_size(rect.min, Vec2::splat(rect.width()));
    p.rect_filled(
        r,
        Rounding::same(scale(r, 16.0, 3.0)),
        theme::accent_press(),
    );
    let inner = Rect::from_center_size(r.center(), Vec2::splat(scale(r, 16.0, 8.0)));
    p.rect_filled(
        inner,
        Rounding::same(scale(r, 16.0, 1.0)),
        theme::with_alpha(Color32::WHITE, 0.85),
    );
}

/// 窗口按钮：最小化（原型 10×10，`rect y=4.6 h=1`）。
///
/// 当前不自绘标题栏设计决策，保留原型对应物；错误提示条的关闭按钮也用不到它。
#[allow(dead_code)]
pub fn win_min(p: &Painter, rect: Rect, color: Color32) {
    let r = Rect::from_min_size(rect.min, Vec2::splat(rect.width()));
    p.rect_filled(
        Rect::from_min_size(map(r, 10.0, 0.0, 4.6), egui::vec2(scale(r, 10.0, 10.0), scale(r, 10.0, 1.0))),
        Rounding::ZERO,
        color,
    );
}

/// 窗口按钮：最大化（空心方框）。当前不自绘标题栏，保留原型对应物。
#[allow(dead_code)]
pub fn win_max(p: &Painter, rect: Rect, color: Color32) {
    let r = Rect::from_min_size(rect.min, Vec2::splat(rect.width()));
    p.rect_stroke(
        Rect::from_min_size(
            map(r, 10.0, 0.6, 0.6),
            Vec2::splat(scale(r, 10.0, 8.8)),
        ),
        Rounding::ZERO,
        Stroke::new(scale(r, 10.0, 1.0), color),
    );
}

/// 窗口按钮：关闭（×）。
pub fn win_close(p: &Painter, rect: Rect, color: Color32) {
    let r = Rect::from_min_size(rect.min, Vec2::splat(rect.width()));
    let w = scale(r, 10.0, 0.9);
    p.line_segment(
        [map(r, 10.0, 0.7, 0.7), map(r, 10.0, 9.3, 9.3)],
        Stroke::new(w, color),
    );
    p.line_segment(
        [map(r, 10.0, 9.3, 0.7), map(r, 10.0, 0.7, 9.3)],
        Stroke::new(w, color),
    );
}

/// 播放（主按钮「扫描」）。
pub fn play(p: &Painter, rect: Rect, color: Color32) {
    p.add(poly(
        rect,
        16.0,
        &[(4.5, 3.2), (4.5, 12.8), (12.8, 8.0)],
        color,
    ));
}

/// 停止（方块）。
pub fn stop(p: &Painter, rect: Rect, color: Color32) {
    p.rect_filled(
        Rect::from_min_size(map(rect, 16.0, 4.0, 4.0), Vec2::splat(scale(rect, 16.0, 8.0))),
        Rounding::same(scale(rect, 16.0, 1.0)),
        color,
    );
}

/// 刷新（圆弧 + 箭头）。
pub fn refresh(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    let c = egui::pos2(rect.left() + 8.0 * s, rect.top() + 8.0 * s);
    let radius = 5.0 * s;
    let stroke = Stroke::new(1.5 * s, color);
    // 原型：M13 8a5 5 0 1 1-1.6-3.7 —— 从右侧顺时针绕一圈到右上。
    let mut points = Vec::new();
    let steps = 28;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        // 0° → -300°（顺时针，屏幕坐标 y 向下）
        let a = -t * 300.0_f32.to_radians();
        points.push(egui::pos2(
            c.x + radius * a.cos(),
            c.y + radius * a.sin(),
        ));
    }
    p.add(Shape::line(points, stroke));
    // 箭头：M13.2 2.2v3.2H10
    p.add(lines(
        rect,
        16.0,
        &[(13.2, 2.2), (13.2, 5.4), (10.0, 5.4)],
        1.5,
        color,
        false,
    ));
}

/// 更新（向下箭头 + 托盘）：16×16 viewBox。
///
/// 只表示"有新版本/检查更新"，不表示"下载完成"——状态差异由角标颜色表达。
pub fn update(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    let stroke = Stroke::new(1.5 * s, color);
    // 竖线 + 箭头
    p.line_segment(
        [
            egui::pos2(rect.left() + 8.0 * s, rect.top() + 2.5 * s),
            egui::pos2(rect.left() + 8.0 * s, rect.top() + 9.0 * s),
        ],
        stroke,
    );
    p.add(lines(
        rect,
        16.0,
        &[(5.2, 6.4), (8.0, 9.2), (10.8, 6.4)],
        1.5,
        color,
        false,
    ));
    // 托盘
    p.add(lines(
        rect,
        16.0,
        &[(3.5, 11.0), (3.5, 13.5), (12.5, 13.5), (12.5, 11.0)],
        1.5,
        color,
        false,
    ));
}

/// 搜索放大镜。
pub fn search(p: &Painter, rect: Rect, color: Color32) {    let s = rect.width() / 16.0;
    p.circle_stroke(
        egui::pos2(rect.left() + 7.0 * s, rect.top() + 7.0 * s),
        4.2 * s,
        Stroke::new(1.6 * s, color),
    );
    p.line_segment(
        [
            egui::pos2(rect.left() + 10.2 * s, rect.top() + 10.2 * s),
            egui::pos2(rect.left() + 14.0 * s, rect.top() + 14.0 * s),
        ],
        Stroke::new(1.6 * s, color),
    );
}

/// 下拉箭头（`⌄`）。
pub fn chevron_down(p: &Painter, rect: Rect, color: Color32, width: f32) {
    p.add(lines(
        rect,
        10.0,
        &[(2.0, 3.6), (5.0, 6.6), (8.0, 3.6)],
        width,
        color,
        false,
    ));
}

/// Treemap 开关图标（4 个圆角方块）。
pub fn grid_tiles(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    let rr = Rounding::same(0.8 * s);
    let boxes = [
        (1.5, 1.5, 7.0, 6.0),
        (9.5, 1.5, 5.0, 9.0),
        (1.5, 8.5, 7.0, 6.0),
        (9.5, 11.5, 5.0, 3.0),
    ];
    for (x, y, w, h) in boxes {
        p.rect_filled(
            Rect::from_min_size(
                egui::pos2(rect.left() + x * s, rect.top() + y * s),
                egui::vec2(w * s, h * s),
            ),
            rr,
            color,
        );
    }
}

/// 文件夹图标（实心，`#E8A33D`）。
///
/// 原型路径带 0.9px 圆角（`c0 .5-.4.9-.9.9H2.3`），这里用直线折点近似。
pub fn folder(p: &Painter, rect: Rect, color: Color32) {
    p.add(poly(
        rect,
        16.0,
        &[
            (1.4, 3.6),
            (5.7, 3.6),
            (7.0, 5.1),
            (14.6, 5.1),
            (14.6, 13.6),
            (2.3, 13.6),
        ],
        color,
    ));
    // 底部两角的小圆角补齐（原型 `border-radius:0 0 .9px .9px` 的 1px 近似）。
    let s = rect.width() / 16.0;
    p.rect_filled(
        Rect::from_min_size(
            egui::pos2(rect.left() + 1.5 * s, rect.top() + 12.7 * s),
            egui::vec2(13.0 * s, 0.9 * s),
        ),
        Rounding::ZERO,
        color,
    );
}

/// 文件图标（描边）。
pub fn file(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    p.add(lines(
        rect,
        16.0,
        &[
            (3.5, 1.8),
            (9.5, 1.8),
            (12.5, 4.8),
            (12.5, 15.2),
            (3.5, 15.2),
        ],
        1.2,
        color,
        true,
    ));
    p.add(Shape::line(
        vec![
            egui::pos2(rect.left() + 9.4 * s, rect.top() + 1.9 * s),
            egui::pos2(rect.left() + 9.4 * s, rect.top() + 5.0 * s),
            egui::pos2(rect.left() + 12.5 * s, rect.top() + 5.0 * s),
        ],
        Stroke::new(1.2 * s, color),
    ));
}

/// 展开/折叠三角（`.twisty`，9×9；展开时旋转 90° 朝下）。
pub fn twisty(p: &Painter, rect: Rect, open: bool, color: Color32) {
    let pts: &[(f32, f32)] = if open {
        &[(1.6, 3.0), (8.4, 3.0), (5.0, 7.2)]
    } else {
        &[(3.0, 1.6), (7.2, 5.0), (3.0, 8.4)]
    };
    p.add(poly(rect, 10.0, pts, color));
}

/// 面包屑分隔符 `›` 的矢量版本。
pub fn crumb_sep(p: &Painter, rect: Rect, color: Color32) {
    p.add(lines(
        rect,
        10.0,
        &[(3.4, 1.6), (6.6, 5.0), (3.4, 8.4)],
        1.2,
        color,
        false,
    ));
}

/// 数据库/驱动器图标（首页卡片左上的小圆点不需要；此处保留给菜单用）。
pub fn dot(p: &Painter, center: Pos2, radius: f32, color: Color32) {
    p.circle_filled(center, radius, color);
}

// ---------- 右键菜单图标（原型 `ICON` 表，viewBox 16×16） ----------

/// 在资源管理器中打开（文件夹 + 分隔线）。
pub fn menu_open(p: &Painter, rect: Rect, color: Color32) {
    p.add(lines(
        rect,
        16.0,
        &[(2.0, 3.2), (6.0, 3.2), (7.3, 4.7), (14.0, 4.7), (14.0, 12.3), (2.0, 12.3)],
        1.4,
        color,
        true,
    ));
    p.line_segment(
        [map(rect, 16.0, 2.0, 9.6), map(rect, 16.0, 14.0, 9.6)],
        Stroke::new(1.4 * rect.width() / 16.0, color),
    );
}

/// 复制（两层方框）。
pub fn menu_copy(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    p.rect_stroke(
        Rect::from_min_size(map(rect, 16.0, 5.0, 5.0), Vec2::splat(8.5 * s)),
        Rounding::same(1.0 * s),
        Stroke::new(1.3 * s, color),
    );
    p.add(lines(
        rect,
        16.0,
        &[(3.0, 10.6), (3.0, 2.4), (11.2, 2.4)],
        1.3,
        color,
        false,
    ));
}

/// 展开子树。
pub fn menu_expand(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    let w = 1.4 * s;
    p.line_segment(
        [map(rect, 16.0, 2.0, 4.2), map(rect, 16.0, 7.0, 4.2)],
        Stroke::new(w, color),
    );
    p.line_segment(
        [map(rect, 16.0, 2.0, 11.8), map(rect, 16.0, 7.0, 11.8)],
        Stroke::new(w, color),
    );
    p.line_segment(
        [map(rect, 16.0, 7.0, 4.2), map(rect, 16.0, 8.4, 5.7)],
        Stroke::new(w, color),
    );
    p.line_segment(
        [map(rect, 16.0, 7.0, 11.8), map(rect, 16.0, 8.4, 10.3)],
        Stroke::new(w, color),
    );
    p.line_segment(
        [map(rect, 16.0, 8.4, 5.7), map(rect, 16.0, 14.0, 5.7)],
        Stroke::new(w, color),
    );
    p.line_segment(
        [map(rect, 16.0, 8.4, 10.3), map(rect, 16.0, 14.0, 10.3)],
        Stroke::new(w, color),
    );
    p.line_segment(
        [map(rect, 16.0, 8.0, 8.0), map(rect, 16.0, 14.0, 8.0)],
        Stroke::new(w, color),
    );
}

/// 排除（圆圈 + 斜杠）。
pub fn menu_exclude(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    p.circle_stroke(
        egui::pos2(rect.left() + 8.0 * s, rect.top() + 8.0 * s),
        5.8 * s,
        Stroke::new(1.4 * s, color),
    );
    p.line_segment(
        [
            egui::pos2(rect.left() + 4.2 * s, rect.top() + 11.8 * s),
            egui::pos2(rect.left() + 11.8 * s, rect.top() + 4.2 * s),
        ],
        Stroke::new(1.4 * s, color),
    );
}

/// 回收站（垃圾桶）。
pub fn menu_trash(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    let w = 1.3 * s;
    p.line_segment(
        [map(rect, 16.0, 2.6, 4.4), map(rect, 16.0, 13.4, 4.4)],
        Stroke::new(w, color),
    );
    p.add(lines(
        rect,
        16.0,
        &[(6.0, 4.4), (6.0, 2.6), (10.0, 2.6), (10.0, 4.4)],
        w,
        color,
        false,
    ));
    p.add(lines(
        rect,
        16.0,
        &[(4.0, 4.4), (4.8, 13.4), (11.2, 13.4), (12.0, 4.4)],
        w,
        color,
        false,
    ));
}

/// 更多（三个点）。
pub fn menu_more(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    for cx in [3.4, 8.0, 12.6] {
        p.circle_filled(
            egui::pos2(rect.left() + cx * s, rect.top() + 8.0 * s),
            1.1 * s,
            color,
        );
    }
}

/// 导出（方框 + 右上箭头）。
pub fn export(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    let w = 1.4 * s;
    p.add(lines(
        rect,
        16.0,
        &[(9.0, 3.0), (3.0, 3.0), (3.0, 13.0), (13.0, 13.0), (13.0, 7.0)],
        w,
        color,
        false,
    ));
    p.line_segment(
        [map(rect, 16.0, 8.0, 8.0), map(rect, 16.0, 14.0, 2.0)],
        Stroke::new(w, color),
    );
    p.add(lines(
        rect,
        16.0,
        &[(9.8, 2.0), (14.0, 2.0), (14.0, 6.2)],
        w,
        color,
        false,
    ));
}

// ---------------------------------------------------------------- 主题图标
//
// 三个状态各一个图标（都按 16×16 viewBox 画，与其它图标同风格）：
//   - 跟随系统 → 半实心圆（左半填充，像"自动"半明半暗）
//   - 浅色     → 太阳（实心圆 + 8 道光芒）
//   - 深色     → 月亮（弯月：大圆减去小圆）

/// 月亮（弯月轮廓，空心描边）。
///
/// 画法：外圆用**弧段**从 -60° 扫到 240°，再用内凹弧回到起点，
/// 形成月牙的封闭路径。只用线段近似，无额外依赖。
pub fn moon(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    let c = rect.center();
    let r_out = 6.0 * s;
    let stroke = Stroke::new(1.5 * s, color);

    // 外弧：从 100° 到 260°（顺时针经过上方，形成月牙外缘）
    let mut pts: Vec<egui::Pos2> = Vec::with_capacity(40);
    let steps = 28;
    for i in 0..=steps {
        let ang = 100.0_f32.to_radians()
            + (260.0_f32 - 100.0_f32).to_radians() * (i as f32) / (steps as f32);
        pts.push(egui::pos2(c.x + r_out * ang.cos(), c.y - r_out * ang.sin()));
    }
    // 内凹弧：圆心向右上偏移，半径更大 → 向内咬出月牙
    let inner_c = egui::pos2(c.x + 3.2 * s, c.y - 2.2 * s);
    let r_in = 5.4 * s;
    for i in (0..=steps).rev() {
        let ang = 100.0_f32.to_radians()
            + (260.0_f32 - 100.0_f32).to_radians() * (i as f32) / (steps as f32);
        pts.push(egui::pos2(
            inner_c.x + r_in * ang.cos(),
            inner_c.y - r_in * ang.sin(),
        ));
    }
    p.add(Shape::line(pts, stroke));
}

/// 太阳：实心圆 + 8 道光线。
pub fn sun(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    let c = rect.center();
    p.add(Shape::circle_filled(c, 3.4 * s, color));
    let rays = [
        (0.0_f32, -1.0_f32),
        (0.707, -0.707),
        (1.0, 0.0),
        (0.707, 0.707),
        (0.0, 1.0),
        (-0.707, 0.707),
        (-1.0, 0.0),
        (-0.707, -0.707),
    ];
    for (dx, dy) in rays {
        let a = egui::pos2(c.x + dx * 5.2 * s, c.y + dy * 5.2 * s);
        let b = egui::pos2(c.x + dx * 7.0 * s, c.y + dy * 7.0 * s);
        p.line_segment([a, b], Stroke::new(1.4 * s, color));
    }
}

/// 跟随系统：左半实心、右半空心的圆（"半自动"语义）。
pub fn theme_auto(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    let c = rect.center();
    let r = 5.6 * s;
    // 外圈
    p.add(Shape::circle_stroke(c, r, Stroke::new(1.5 * s, color)));
    // 左半实心（用扇区近似：从 90° 到 270° 的半圆多边形）
    let mut pts: Vec<egui::Pos2> = Vec::with_capacity(18);
    for i in 0..=16 {
        let ang = std::f32::consts::PI * 0.5
            + std::f32::consts::PI * (i as f32) / 16.0;
        pts.push(egui::pos2(
            c.x + r * ang.cos(),
            c.y - r * ang.sin(),
        ));
    }
    p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// 齿轮（设置）：8 齿外轮廓 + 中心圆孔。
pub fn gear(p: &Painter, rect: Rect, color: Color32) {
    let s = rect.width() / 16.0;
    let c = rect.center();
    let stroke = Stroke::new(1.4 * s, color);
    let mut pts: Vec<egui::Pos2> = Vec::with_capacity(16);
    for i in 0..16 {
        let ang = i as f32 * std::f32::consts::TAU / 16.0 - std::f32::consts::FRAC_PI_2;
        let r = if i % 2 == 0 { 7.5 * s } else { 5.6 * s };
        pts.push(egui::pos2(c.x + r * ang.cos(), c.y + r * ang.sin()));
    }
    p.add(Shape::closed_line(pts, stroke));
    p.add(Shape::circle_stroke(c, 2.6 * s, stroke));
}
