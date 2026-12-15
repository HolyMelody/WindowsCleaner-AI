// 太极量规的几何：全部在 300×300 的盘内坐标里算，界面只负责显示。
// 三种读法：甲 螺旋双鱼（面积分黑白）／乙 真太极 + 八卦／丙 太极旋转 + 外环刻度。
// 另含：黑水的六层水脉、他盘的整朵莲花。

use crate::{Flow, Tri};

const X: f32 = 150.0;
const Y: f32 = 150.0;
const R: f32 = 104.0;
const RING: f32 = R + 34.0;

fn p(cx: f32, cy: f32, r: f32, deg: f32) -> (f32, f32) {
    let t = deg.to_radians();
    (cx + r * t.cos(), cy + r * t.sin())
}

fn circle_cmd(cx: f32, cy: f32, r: f32) -> String {
    format!(
        "M {:.2} {:.2} A {:.2} {:.2} 0 1 1 {:.2} {:.2} A {:.2} {:.2} 0 1 1 {:.2} {:.2} Z",
        cx - r,
        cy,
        r,
        r,
        cx + r,
        cy,
        r,
        r,
        cx - r,
        cy
    )
}

fn taiji(rot: f32) -> (String, String, String, String) {
    let black = circle_cmd(X, Y, R);
    // 白鱼外弧比黑圆多 0.7px：两条边界完全重合会渗出一圈发白的虚线
    let r2 = R / 2.0;
    let ro = R + 0.7;
    let (tx, ty) = p(X, Y, ro, -90.0 + rot);
    let (bx, by) = p(X, Y, ro, 90.0 + rot);
    let light = format!(
        "M {:.2} {:.2} A {:.2} {:.2} 0 0 1 {:.2} {:.2} A {:.2} {:.2} 0 0 1 {:.2} {:.2} A {:.2} {:.2} 0 0 0 {:.2} {:.2} Z",
        tx, ty, ro, ro, bx, by, r2, r2, X, Y, r2, r2, tx, ty
    );
    let er = R * 0.085;
    let (e1x, e1y) = p(X, Y, r2, -90.0 + rot);
    let (e2x, e2y) = p(X, Y, r2, 90.0 + rot);
    (black, light, circle_cmd(e1x, e1y, er), circle_cmd(e2x, e2y, er))
}

/// The free-space island grows inside an ink-black disk. Its radial contour is
/// gently irregular, and its sampled area is normalized to the available share.
fn free_island(free: f32, rot: f32) -> String {
    let q = free.clamp(0.0, 1.0);
    if q <= 0.0 { return String::new(); }
    if q >= 1.0 { return circle_cmd(X, Y, R); }

    const N: usize = 180;
    let contour = |angle: f32, wobble: f32| {
        1.0 + wobble * (0.10 * (2.0 * angle + rot).sin() + 0.035 * (3.0 * angle - rot).sin())
    };
    let area_scale = |wobble: f32| {
        let mut sum = 0.0f32;
        let mut max_radius = 0.0f32;
        for i in 0..N {
            let a = std::f32::consts::TAU * i as f32 / N as f32;
            let r = contour(a, wobble);
            sum += r * r;
            max_radius = max_radius.max(r);
        }
        (sum / N as f32, max_radius)
    };

    // Keep the organic contour while it fits inside the disk. As the free area
    // approaches 100%, relax it smoothly toward a full circle.
    let (full_mean, full_max) = area_scale(1.0);
    let mut wobble = 1.0f32;
    if q > full_mean / (full_max * full_max) {
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..24 {
            let mid = (lo + hi) * 0.5;
            let (mean, max_radius) = area_scale(mid);
            if mean / (max_radius * max_radius) > q { lo = mid; } else { hi = mid; }
        }
        wobble = (lo + hi) * 0.5;
    }
    let (mean, _) = area_scale(wobble);
    let scale = R * (q / mean).sqrt();
    let mut path = String::with_capacity(N * 22);
    for i in 0..N {
        let a = std::f32::consts::TAU * i as f32 / N as f32;
        let r = scale * contour(a, wobble);
        let x = X + r * a.cos();
        let y = Y + r * a.sin();
        path.push_str(&format!("{} {:.2} {:.2} ", if i == 0 { "M" } else { "L" }, x, y));
    }
    path.push_str("Z");
    path
}

/// Equal-sized opposing eyes add a restrained twin-fish cue without changing
/// the net black/white area; they disappear near empty/full limits.
fn fish_eyes(free: f32, rot: f32) -> (String, String) {
    let q = free.clamp(0.0, 1.0);
    if !(0.08..=0.74).contains(&q) { return (String::new(), String::new()); }
    let eye_r = R * 0.045;
    let mut min_angle = 0.0f32;
    let mut min_shape = f32::MAX;
    for i in 0..180 {
        let a = std::f32::consts::TAU * i as f32 / 180.0;
        let shape = 1.0 + 0.10 * (2.0 * a + rot).sin() + 0.035 * (3.0 * a - rot).sin();
        if shape < min_shape { min_shape = shape; min_angle = a; }
    }
    let (wx, wy) = p(X, Y, R * 0.90, min_angle.to_degrees());
    (circle_cmd(wx, wy, eye_r), circle_cmd(X, Y, eye_r))
}

// 先天八卦：乾111 兑110 离101 震100 巽011 坎010 艮001 坤000
const PAT: [[i32; 3]; 8] = [
    [1, 1, 1],
    [1, 1, 0],
    [1, 0, 1],
    [1, 0, 0],
    [0, 1, 1],
    [0, 1, 0],
    [0, 0, 1],
    [0, 0, 0],
];

fn quad(s: &mut String, pts: [(f32, f32); 4]) {
    s.push_str(&format!(
        "M {:.2} {:.2} L {:.2} {:.2} L {:.2} {:.2} L {:.2} {:.2} Z ",
        pts[0].0, pts[0].1, pts[1].0, pts[1].1, pts[2].0, pts[2].1, pts[3].0, pts[3].1
    ));
}

fn trigram(cmds: &mut String, cx: f32, cy: f32, angle: f32, pat: [i32; 3]) {
    let rot = (angle + 90.0).to_radians();
    let (s, c) = (rot.sin(), rot.cos());
    let (w, h, gap) = (15.0f32, 1.8f32, 3.0f32);
    for k in 0..3 {
        let oy = (k as f32 - 1.0) * (h + gap);
        let segs: Vec<(f32, f32)> = if pat[k] == 1 {
            vec![(-w / 2.0, w / 2.0)]
        } else {
            vec![(-w / 2.0, -1.6), (1.6, w / 2.0)]
        };
        for (x0, x1) in segs {
            let mut pts = [(0.0f32, 0.0f32); 4];
            for (i, (lx, ly)) in [
                (x0, oy - h / 2.0),
                (x1, oy - h / 2.0),
                (x1, oy + h / 2.0),
                (x0, oy + h / 2.0),
            ]
            .iter()
            .enumerate()
            {
                let rx = lx * c - ly * s;
                let ry = lx * s + ly * c;
                pts[i] = (cx + rx, cy + ry);
            }
            quad(cmds, pts);
        }
    }
}

// ── 黑水 ──
// 画在首页自己的坐标里：右端接太极盘底，左端接纸的左边（也就是左栏边），
// 视框固定 400×120，界面负责摆放与横向拉伸——这样窗口多大、盘多大都不会错位。

const WX0: f32 = 400.0;
const WX1: f32 = 0.0;

fn bez(t: f32) -> (f32, f32) {
    let p0 = (WX0, 22.0);
    let c = (236.0, 104.0);
    let p2 = (WX1, 70.0);
    let u = 1.0 - t;
    (
        u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p2.0,
        u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p2.1,
    )
}

fn bez_d(t: f32) -> (f32, f32) {
    let p0 = (WX0, 22.0);
    let c = (236.0, 104.0);
    let p2 = (WX1, 70.0);
    let u = 1.0 - t;
    (
        2.0 * u * (c.0 - p0.0) + 2.0 * t * (p2.0 - c.0),
        2.0 * u * (c.1 - p0.1) + 2.0 * t * (p2.1 - c.1),
    )
}

fn strand(w0: f32, amp: f32, phase: f32, side: f32) -> String {
    let n = 30;
    let mut top: Vec<(f32, f32)> = Vec::with_capacity(n + 1);
    let mut bot: Vec<(f32, f32)> = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = (i as f32) / (n as f32);
        let (cx, cy) = bez(t);
        let (ddx, ddy) = bez_d(t);
        let l = (ddx * ddx + ddy * ddy).sqrt().max(0.0001);
        let nx = -ddy / l;
        let ny = ddx / l;
        let wob = amp * (t * 7.4 + phase).sin() * (1.0 - t).powf(0.7);
        let w = w0 * (1.0 - t.powf(2.2));
        let (mx, my) = (cx + nx * (wob + side), cy + ny * (wob + side));
        top.push((mx + nx * w * 0.5, my + ny * w * 0.5));
        bot.push((mx - nx * w * 0.5, my - ny * w * 0.5));
    }
    let mut s = String::new();
    for (i, (x, y)) in top.iter().enumerate() {
        s.push_str(&format!(
            "{} {:.2} {:.2}",
            if i == 0 { "M" } else { "L" },
            x,
            y
        ));
    }
    for (x, y) in bot.iter().rev() {
        s.push_str(&format!(" L {:.2} {:.2}", x, y));
    }
    s.push_str(" Z");
    s
}

/// 三层水脉。几何每帧重算（三个 61 点的折线，15fps 下可以忽略），
/// 相位往前走，看上去水真的在流——之前只改透明度，那就是一幅静止的画。
pub fn water(phase: f32) -> Vec<Flow> {
    // (宽度, 基准透明度, 摆动幅度, 相位偏移, 流速)
    let defs = [
        (30.0f32, 0.10f32, 2.4f32, 0.0f32, 0.55f32),
        (15.0, 0.30, 2.9, 1.9, 0.85),
        (5.0, 0.70, 3.6, 3.4, 1.25),
    ];
    defs.iter()
        .map(|(w, a, amp, ph0, speed)| {
            // 慢的那层几乎不呼吸，快的那层呼吸明显，三层不同步才像水
            let breath = 0.78 + 0.22 * ((phase * speed * 2.0 + ph0).sin());
            Flow {
                cmds: strand(*w, *amp, ph0 + phase * speed * 2.4, 0.0).into(),
                alpha: a * breath,
            }
        })
        .collect()
}

// ── 莲花 ──

/// 一整朵莲花（8 瓣，不看瓣数）：used 比例决定几瓣被墨浸到。
/// 线描：每瓣是闭合水滴形轮廓，界面只描边不填色。
/// 返回 (live, dead)，都是 56×44 视框里的路径。
pub fn lotus(frac: f32) -> (String, String) {
    let (bx0, by0) = (28.0f32, 40.0f32);
    let lit = (frac.clamp(0.0, 1.0) * 8.0).round() as usize;
    // 由花心往外开：正中的先浸，最外两瓣最后
    let order: [f32; 8] = [-90.0, -74.0, -106.0, -58.0, -122.0, -42.0, -138.0, -26.0];
    let mut live = String::new();
    let mut dead = String::new();
    for (slot, deg) in order.iter().enumerate() {
        let span = (deg + 90.0).abs();
        let len = 29.0 - span * 0.115;
        let wide = 9.0 - span * 0.035;
        let (tx, ty) = p(bx0, by0, len, *deg);
        let (mx, my) = p(bx0, by0, len * 0.52, *deg);
        let (px, py) = p(0.0, 0.0, wide, *deg + 90.0);
        let one = format!(
            "M {:.2} {:.2} Q {:.2} {:.2} {:.2} {:.2} Q {:.2} {:.2} {:.2} {:.2} Z ",
            bx0,
            by0,
            mx + px,
            my + py,
            tx,
            ty,
            mx - px,
            my - py,
            bx0,
            by0
        );
        if slot < lit {
            live.push_str(&one);
        } else {
            dead.push_str(&one);
        }
    }
    (live, dead)
}

// ── 一帧 ──

pub struct Frame {
    pub black: String,
    pub light: String,
    pub eye_a: String,
    pub eye_b: String,
    pub marker: String,
    pub tris: Vec<Tri>,
}

pub fn frame(mode: i32, frac: f32, spin: f32) -> Frame {
    let f = frac.clamp(0.0, 1.0);
    let inked = (f * 8.0).round() as i32;
    let mut tris: Vec<Tri> = Vec::new();
    if mode != 0 {
        for i in 0..8 {
            let ang = -90.0 + (i as f32) * 45.0 + spin;
            let (cx, cy) = p(X, Y, RING, ang);
            let mut cmds = String::new();
            trigram(&mut cmds, cx, cy, ang, PAT[i as usize]);
            tris.push(Tri {
                cmds: cmds.into(),
                lit: i < inked,
                fade: 1.0,
            });
        }
    }
    match mode {
        0 => {
            let rot = -90.0 + spin;
            let free = 1.0 - f;
            let (e1, e2) = fish_eyes(free, rot);
            Frame {
                tris,
                black: circle_cmd(X, Y, R),
                light: free_island(free, rot),
                eye_a: e1,
                eye_b: e2,
                marker: String::new(),
            }
        }
        2 => {
            let rot = f * 360.0 - 90.0;
            let (b, l, e1, e2) = taiji(rot);
            let (mx, my) = p(X, Y, RING + 10.0, -90.0 + f * 360.0 + spin);
            Frame {
                tris,
                black: b,
                light: l,
                eye_a: e1,
                eye_b: e2,
                marker: circle_cmd(mx, my, 2.8),
            }
        }
        _ => {
            let (b, l, e1, e2) = taiji(0.0);
            Frame {
                tris,
                black: b,
                light: l,
                eye_a: e1,
                eye_b: e2,
                marker: String::new(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn polygon_area(path: &str) -> f32 {
        let mut points = Vec::new();
        let mut tokens = path.split_whitespace();
        while let Some(command) = tokens.next() {
            if command == "Z" { break; }
            assert!(command == "M" || command == "L");
            let x: f32 = tokens.next().unwrap().parse().unwrap();
            let y: f32 = tokens.next().unwrap().parse().unwrap();
            points.push((x, y));
        }
        let mut sum = 0.0f32;
        for i in 0..points.len() {
            let (x1, y1) = points[i];
            let (x2, y2) = points[(i + 1) % points.len()];
            sum += x1 * y2 - x2 * y1;
        }
        sum.abs() * 0.5
    }

    #[test]
    fn free_island_area_matches_available_share_and_stays_inside_disk() {
        for free in [0.01f32, 0.08, 0.25, 0.50, 0.74, 0.78, 0.80, 0.90, 0.99] {
            let path = free_island(free, 23.0);
            let ratio = polygon_area(&path) / (std::f32::consts::PI * R * R);
            assert!((ratio - free).abs() < 0.001, "free={free} rendered={ratio}");
            let mut tokens = path.split_whitespace();
            while let Some(command) = tokens.next() {
                if command == "Z" { break; }
                let x: f32 = tokens.next().unwrap().parse().unwrap();
                let y: f32 = tokens.next().unwrap().parse().unwrap();
                assert!((x - X).hypot(y - Y) <= R + 0.02, "free={free} point outside disk");
            }
        }
    }

    #[test]
    fn gauge_modes_keep_capacity_extremes_defined() {
        let empty = frame(0, 0.0, 0.0);
        let full = frame(0, 1.0, 0.0);
        assert_eq!(empty.light, circle_cmd(X, Y, R));
        assert!(full.light.is_empty());
        assert!(!empty.black.is_empty());
        assert!(!full.black.is_empty());
    }
}
