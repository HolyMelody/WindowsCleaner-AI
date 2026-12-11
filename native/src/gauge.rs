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

fn spiral(f: f32) -> String {
    let q = 3.0f32;
    let a = 2.0 * std::f32::consts::PI * f / (2.0 * q / (2.0 * q + 1.0));
    let a0 = -std::f32::consts::PI / 2.0;
    let n = 200;
    let mut s = String::new();
    for i in 0..=n {
        let t = a0 + a * (i as f32) / (n as f32);
        let (x, y) = (X + R * t.cos(), Y + R * t.sin());
        s.push_str(&format!(
            "{} {:.2} {:.2}",
            if i == 0 { "M" } else { "L" },
            x,
            y
        ));
    }
    for i in (0..=n).rev() {
        let u = (i as f32) / (n as f32);
        let r = R * (1.0 - u).powf(q);
        let t = a0 + a - a * u;
        let (x, y) = (X + r * t.cos(), Y + r * t.sin());
        s.push_str(&format!(" L {:.2} {:.2}", x, y));
    }
    s.push_str(" Z");
    s
}

fn spiral_eyes(f: f32) -> (String, String) {
    let q = 3.0f32;
    let a = 2.0 * std::f32::consts::PI * f / (2.0 * q / (2.0 * q + 1.0));
    let a0 = -std::f32::consts::PI / 2.0;
    let er = R * 0.075;
    let hb = a0 - 0.55;
    let hw = a0 + a - 0.55;
    let (x1, y1) = (X + R * 0.52 * hb.cos(), Y + R * 0.52 * hb.sin());
    let (x2, y2) = (X + R * 0.52 * hw.cos(), Y + R * 0.52 * hw.sin());
    (circle_cmd(x1, y1, er), circle_cmd(x2, y2, er))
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

/// 中心线：二次贝塞尔。探针里是窗口坐标，这里整体平移到本程序的盘底。
fn bez(t: f32, dx: f32, dy: f32) -> (f32, f32) {
    let p0 = (250.0 + dx, 326.0 + dy);
    let c = (172.0 + dx, 342.0 + dy);
    let p2 = (58.0 + dx, 324.0 + dy);
    let u = 1.0 - t;
    (
        u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p2.0,
        u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p2.1,
    )
}

fn bez_d(t: f32, dx: f32, dy: f32) -> (f32, f32) {
    let p0 = (250.0 + dx, 326.0 + dy);
    let c = (172.0 + dx, 342.0 + dy);
    let p2 = (58.0 + dx, 324.0 + dy);
    let u = 1.0 - t;
    (
        2.0 * u * (c.0 - p0.0) + 2.0 * t * (p2.0 - c.0),
        2.0 * u * (c.1 - p0.1) + 2.0 * t * (p2.1 - c.1),
    )
}

fn water_shape(p: f32) -> (f32, f32) {
    let grow = 180.0 / 1400.0;
    let flow_end = 1000.0 / 1400.0;
    if p <= 0.0 {
        (0.0, 0.0)
    } else if p < grow {
        let g = p / grow;
        (g, g)
    } else if p < flow_end {
        (1.0, 1.0)
    } else {
        let q = ((p - flow_end) / (1.0 - flow_end)).min(1.0);
        (1.0 - q * 0.12, (1.0 - q).powf(1.15))
    }
}

fn strand(p: f32, w0: f32, amp: f32, phase: f32, side: f32, dx: f32, dy: f32) -> String {
    let (len, scale) = water_shape(p);
    if len <= 0.001 || scale <= 0.002 {
        return String::new();
    }
    let n = 26;
    let mut top: Vec<(f32, f32)> = Vec::with_capacity(n + 1);
    let mut bot: Vec<(f32, f32)> = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = len * (i as f32) / (n as f32);
        let (cx, cy) = bez(t, dx, dy);
        let (ddx, ddy) = bez_d(t, dx, dy);
        let l = (ddx * ddx + ddy * ddy).sqrt().max(0.0001);
        let nx = -ddy / l;
        let ny = ddx / l;
        let wob = amp * (t * 8.6 + phase).sin() * (1.0 - t).powf(0.8);
        let head = (t / 0.06).min(1.0).sqrt();
        let w = w0 * head * (1.0 - t.powf(2.3)) * scale;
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

/// 六层同中心线叠出来的一股墨：外层宽而淡，里层窄而浓。
pub fn flows(p: f32, dx: f32, dy: f32) -> Vec<Flow> {
    let ph = p * 9.0;
    let defs = [
        (24.0f32, 0.12f32, 2.2f32, 0.0f32, 0.0f32),
        (16.0, 0.16, 2.4, 0.6, 0.0),
        (9.0, 0.22, 2.6, 1.2, 0.0),
        (3.5, 0.30, 2.8, 1.8, 0.0),
        (1.0, 0.15, 3.6, 3.1, 6.0),
        (1.0, 0.15, 3.6, 4.4, -6.0),
    ];
    defs.iter()
        .map(|(w, a, amp, ph0, side)| Flow {
            cmds: strand(p, *w, *amp, ph + ph0, *side, dx, dy).into(),
            alpha: *a,
        })
        .collect()
}

/// 轻量版：只留三层最浓的水脉，清理期间每帧只改透明度，不再重算几何。
pub fn flows_light(p: f32, dx: f32, dy: f32) -> Vec<Flow> {
    let defs = [
        (9.0f32, 0.22f32, 2.6f32, 1.2f32, 0.0f32),
        (3.5, 0.30, 2.8, 1.8, 0.0),
        (1.0, 0.18, 3.6, 3.1, 0.0),
    ];
    defs.iter()
        .map(|(w, a, amp, ph0, side)| Flow {
            cmds: strand(p, *w, *amp, *ph0, *side, dx, dy).into(),
            alpha: *a,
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
            let (e1, e2) = spiral_eyes(f);
            Frame {
                tris,
                black: spiral(f),
                light: String::new(),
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