//! Draws the placeholder art into `assets/`, until there is hand-drawn art.

use std::error::Error;
use std::fs;
use std::path::Path;

use image::{Rgba, RgbaImage};

type Colour = u32;

const BAYER: [[f32; 4]; 4] = [
    [0.0, 8.0, 2.0, 10.0],
    [12.0, 4.0, 14.0, 6.0],
    [3.0, 11.0, 1.0, 9.0],
    [15.0, 7.0, 13.0, 5.0],
];

fn noise(a: i32, b: i32) -> u32 {
    let mut x = (a as u32).wrapping_mul(0x9e37_79b1) ^ (b as u32).wrapping_mul(0x85eb_ca77);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae3d);
    x ^ (x >> 16)
}

fn rgba(c: Colour) -> Rgba<u8> {
    Rgba([(c >> 16) as u8, (c >> 8) as u8, c as u8, 255])
}

struct Art(RgbaImage);

impl Art {
    fn new(w: u32, h: u32) -> Self {
        Self(RgbaImage::new(w, h))
    }

    fn set(&mut self, x: i32, y: i32, c: Colour) {
        if x >= 0 && y >= 0 && (x as u32) < self.0.width() && (y as u32) < self.0.height() {
            self.0.put_pixel(x as u32, y as u32, rgba(c));
        }
    }

    fn opaque(&self, x: i32, y: i32) -> bool {
        x >= 0
            && y >= 0
            && (x as u32) < self.0.width()
            && (y as u32) < self.0.height()
            && self.0.get_pixel(x as u32, y as u32).0[3] > 0
    }

    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Colour) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.set(xx, yy, c);
            }
        }
    }

    fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, c: Colour) {
        for y in (cy - ry) as i32..=(cy + ry) as i32 + 1 {
            for x in (cx - rx) as i32..=(cx + rx) as i32 + 1 {
                let dx = (x as f32 + 0.5 - cx) / rx;
                let dy = (y as f32 + 0.5 - cy) / ry;
                if dx * dx + dy * dy <= 1.0 {
                    self.set(x, y, c);
                }
            }
        }
    }

    /// Filled triangle.
    fn tri(&mut self, p: [(i32, i32); 3], c: Colour) {
        let edge = |a: (i32, i32), b: (i32, i32), x: i32, y: i32| {
            (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0)
        };
        let xs = p.map(|v| v.0);
        let ys = p.map(|v| v.1);
        for y in ys.into_iter().min().unwrap_or(0)..=ys.into_iter().max().unwrap_or(0) {
            for x in xs.into_iter().min().unwrap_or(0)..=xs.into_iter().max().unwrap_or(0) {
                let e = [
                    edge(p[0], p[1], x, y),
                    edge(p[1], p[2], x, y),
                    edge(p[2], p[0], x, y),
                ];
                if e.iter().all(|&v| v >= 0) || e.iter().all(|&v| v <= 0) {
                    self.set(x, y, c);
                }
            }
        }
    }

    fn line(&mut self, (x0, y0): (i32, i32), (x1, y1): (i32, i32), c: Colour) {
        let n = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let x = (x0 as f32 + (x1 - x0) as f32 * t).round() as i32;
            let y = (y0 as f32 + (y1 - y0) as f32 * t).round() as i32;
            self.set(x, y, c);
        }
    }

    /// Vertical gradient through the colours, dithered between neighbours.
    fn sky(&mut self, height: i32, colours: &[Colour]) {
        for y in 0..height {
            let t = y as f32 / height as f32 * (colours.len() - 1) as f32;
            let band = (t as usize).min(colours.len() - 2);
            // Flat bands with a short dithered step between them.
            let blend = ((t - band as f32 - 0.5) * 2.5 + 0.5).clamp(0.0, 1.0);
            for x in 0..self.0.width() as i32 {
                let threshold = (BAYER[y as usize % 4][x as usize % 4] + 0.5) / 16.0;
                self.set(x, y, colours[band + usize::from(blend > threshold)]);
            }
        }
    }

    /// Ridge of hills or mountains filled down to the bottom.
    fn ridge(&mut self, points: &[(i32, i32)], c: Colour, rim: Colour) {
        for pair in points.windows(2) {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            for x in x0..x1 {
                let t = (x - x0) as f32 / (x1 - x0) as f32;
                let y = (y0 as f32 + (y1 - y0) as f32 * t).round() as i32
                    + (noise(x / 2, y0) % 2) as i32;
                self.rect(x, y, 1, self.0.height() as i32 - y, c);
                self.set(x, y, rim);
            }
        }
    }

    fn pine(&mut self, x: i32, base: i32, h: i32, c: Colour, rim: Colour) {
        for y in 0..h - 2 {
            let w = y * 2 / 5 + (y % 4) / 2;
            self.rect(x - w, base - h + y, w * 2 + 1, 1, c);
            if y % 4 == 3 {
                self.set(x - w, base - h + y, rim);
            }
        }
        self.rect(x, base - 2, 1, 3, c);
    }

    /// One pixel outline around everything drawn.
    fn outline(&mut self, c: Colour) {
        let (w, h) = (self.0.width() as i32, self.0.height() as i32);
        let edge: Vec<(i32, i32)> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                !self.opaque(x, y)
                    && [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .iter()
                        .any(|(dx, dy)| self.opaque(x + dx, y + dy))
            })
            .collect();
        for (x, y) in edge {
            self.set(x, y, c);
        }
    }
}

fn strip(frames: Vec<Art>) -> Art {
    let (w, h) = (32, 32);
    let mut out = Art::new(w * frames.len() as u32, h);
    for (i, frame) in frames.iter().enumerate() {
        image::imageops::replace(&mut out.0, &frame.0, i64::from(w) * i as i64, 0);
    }
    out
}

// ---------------------------------------------------------------- cat

const INK: Colour = 0x2b1a2e;
const FUR: Colour = 0xf0923c;
const SHADE: Colour = 0xc4622d;
const CREAM: Colour = 0xffe3b8;
const PINK: Colour = 0xf2728c;
const WHITE: Colour = 0xffffff;
const PHONES: Colour = 0x3fd0c9;
const PHONES_DARK: Colour = 0x23858f;

#[derive(Clone, Copy, PartialEq)]
enum Eyes {
    Open,
    Shut,
    Happy,
    Sad,
}

fn head(a: &mut Art, x: i32, y: i32, eyes: Eyes) {
    let (fx, fy) = (x as f32, y as f32);
    a.tri([(x - 9, y - 1), (x - 8, y - 10), (x - 2, y - 6)], FUR);
    a.tri([(x + 8, y - 1), (x + 7, y - 10), (x + 1, y - 6)], FUR);
    a.tri([(x - 7, y - 4), (x - 7, y - 8), (x - 4, y - 6)], PINK);
    a.tri([(x + 6, y - 4), (x + 6, y - 8), (x + 3, y - 6)], PINK);
    a.ellipse(fx, fy, 10.0, 7.5, FUR);
    // Stripes and muzzle.
    a.rect(x - 1, y - 7, 2, 3, SHADE);
    a.rect(x - 4, y - 7, 1, 2, SHADE);
    a.rect(x + 3, y - 7, 1, 2, SHADE);
    a.ellipse(fx, fy + 3.5, 5.0, 3.2, CREAM);
    for side in [-1, 1] {
        let ex = if side < 0 { x - 6 } else { x + 4 };
        match eyes {
            Eyes::Open => {
                a.rect(ex, y - 2, 2, 3, INK);
                a.set(ex, y - 2, WHITE);
            }
            Eyes::Shut => a.rect(ex - 1, y, 4, 1, INK),
            Eyes::Happy => {
                a.rect(ex, y - 2, 2, 1, INK);
                a.set(ex - 1, y - 1, INK);
                a.set(ex + 2, y - 1, INK);
            }
            Eyes::Sad => {
                a.rect(ex, y - 1, 2, 2, INK);
                a.set(ex, y - 1, WHITE);
                a.set(ex + if side < 0 { 1 } else { 0 }, y - 3, INK);
                a.set(ex + if side < 0 { 2 } else { -1 }, y - 4, INK);
            }
        }
        a.rect(x + side * 7 - 1, y + 2, 2, 1, PINK);
    }
    a.rect(x - 1, y + 2, 2, 1, PINK);
    if eyes == Eyes::Sad {
        a.rect(x - 1, y + 4, 2, 1, INK);
        a.set(x - 2, y + 5, INK);
        a.set(x + 1, y + 5, INK);
    } else {
        a.set(x - 3, y + 3, INK);
        a.set(x + 2, y + 3, INK);
        a.rect(x - 2, y + 4, 4, 1, INK);
        a.rect(x - 1, y + 5, 2, 1, PINK);
    }
}

fn headphones(a: &mut Art, x: i32, y: i32) {
    for (dx, dy) in [
        (-9, -5),
        (-7, -7),
        (-4, -9),
        (0, -9),
        (3, -9),
        (6, -7),
        (8, -5),
    ] {
        a.rect(x + dx - 1, y + dy, 3, 2, PHONES_DARK);
    }
    for side in [x - 12, x + 9] {
        a.rect(side, y - 3, 3, 7, PHONES);
        a.rect(side, y + 2, 3, 2, PHONES_DARK);
        a.set(side + 1, y - 2, WHITE);
    }
}

fn tail(a: &mut Art, tip: i32, lift: i32) {
    for (i, (dx, dy)) in [
        (22, 27),
        (25, 27),
        (27, 25),
        (28 + tip / 2, 22 - lift / 2),
        (27 + tip, 19 - lift),
    ]
    .windows(2)
    .map(|p| (p[0], p[1]))
    .enumerate()
    {
        for o in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let colour = if i == 3 { CREAM } else { SHADE };
            a.line((dx.0 + o.0, dx.1 + o.1), (dy.0 + o.0, dy.1 + o.1), colour);
        }
    }
}

fn body(a: &mut Art, x: i32) {
    a.ellipse(x as f32, 24.0, 8.5, 7.0, FUR);
    a.ellipse(x as f32, 25.0, 4.5, 5.0, CREAM);
    a.rect(x - 8, 22, 3, 1, SHADE);
    a.rect(x + 5, 22, 3, 1, SHADE);
}

fn paw(a: &mut Art, x: i32, y: i32) {
    a.ellipse(x as f32 + 2.0, y as f32 + 1.5, 2.6, 2.0, CREAM);
    a.set(x + 1, y + 2, SHADE);
    a.set(x + 3, y + 2, SHADE);
}

fn cat_idle(i: i32) -> Art {
    let mut a = Art::new(32, 32);
    tail(&mut a, [0, 1, 2, 1, 0, -1, -2, -1][i as usize], 0);
    body(&mut a, 15);
    paw(&mut a, 9, 28);
    paw(&mut a, 17, 28);
    let breath = i32::from((2..6).contains(&i));
    head(
        &mut a,
        15,
        14 + breath,
        if i == 6 { Eyes::Shut } else { Eyes::Open },
    );
    a.outline(INK);
    a
}

fn cat_dance(i: i32) -> Art {
    let mut a = Art::new(32, 32);
    // Left, up, right, up.
    let lean = [-3, -1, 0, 1, 3, 1, 0, -1][i as usize];
    let bob = [2, 0, -1, 0, 2, 0, -1, 0][i as usize];
    tail(&mut a, -lean, 2);
    body(&mut a, 15 + lean / 3);
    paw(&mut a, 8, 28);
    paw(&mut a, 18, 28);
    let (left, right) = match i / 2 {
        0 => (17, 24),
        2 => (24, 17),
        _ => (22, 22),
    };
    head(
        &mut a,
        15 + lean,
        14 + bob,
        if i % 4 >= 2 { Eyes::Happy } else { Eyes::Open },
    );
    headphones(&mut a, 15 + lean, 14 + bob);
    paw(&mut a, 3, left);
    paw(&mut a, 23, right);
    a.outline(INK);
    a
}

fn cat_sleep(i: i32) -> Art {
    let mut a = Art::new(32, 32);
    let rise = i as f32;
    // A loaf, curled with the tail in front.
    a.ellipse(18.0, 25.0 - rise / 2.0, 12.0, 6.5 + rise / 2.0, FUR);
    for x in [17, 21, 25] {
        a.rect(x, 19 - i + (x - 17) / 4, 2, 4, SHADE);
    }
    a.tri([(3, 22), (4, 15), (9, 19)], FUR);
    a.tri([(17, 22), (16, 15), (11, 19)], FUR);
    a.tri([(5, 20), (5, 17), (7, 19)], PINK);
    a.tri([(15, 20), (15, 17), (13, 19)], PINK);
    a.ellipse(10.0, 24.0, 8.0, 6.0, FUR);
    a.ellipse(10.0, 26.5, 4.5, 2.8, CREAM);
    a.rect(5, 24, 4, 1, INK);
    a.rect(12, 24, 4, 1, INK);
    a.rect(9, 26, 2, 1, PINK);
    for y in [29, 30] {
        a.line((13, y), (28, y), SHADE);
    }
    a.rect(12, 28, 4, 2, CREAM);
    a.outline(INK);
    a
}

fn cat_offline(i: i32) -> Art {
    let mut a = Art::new(32, 32);
    tail(&mut a, 0, -4);
    body(&mut a, 15);
    paw(&mut a, 9, 28);
    paw(&mut a, 17, 28);
    head(&mut a, 15, 14, Eyes::Sad);
    paw(&mut a, 7, 23);
    a.outline(INK);
    // The unplugged cable: held by one paw, its plug far from the socket.
    let cable = 0x8d93a8;
    a.line((8, 25), (3, 27), cable);
    a.line((3, 27), (2, 31), cable);
    a.rect(9, 22, 3, 3, 0xd5d9e6);
    a.rect(9, 20, 1, 2, 0xffd966);
    a.rect(11, 20, 1, 2, 0xffd966);
    if i == 1 {
        for (x, y) in [(10, 18), (7, 19), (13, 19)] {
            a.set(x, y, 0xfff27a);
        }
    }
    a
}

fn ghost(i: i32) -> Art {
    let (body, shade, ink, blush) = (0xe8ecff, 0xaab4ee, 0x35305e, 0xff9ebc);
    let mut a = Art::new(32, 32);
    let y = [0, 1, 2, 1][i as usize];
    a.ellipse(16.0, 13.0 + y as f32, 10.0, 10.0, shade);
    a.rect(6, 13 + y, 20, 12, shade);
    a.ellipse(14.8, 12.0 + y as f32, 8.6, 8.8, body);
    a.rect(7, 12 + y, 17, 12, body);
    for x in 6..26 {
        let drop = [0, 2, 3, 3, 2, 0][((x + i * 2) % 6) as usize];
        a.rect(x, 25 + y, 1, drop, if x > 22 { shade } else { body });
    }
    a.ellipse(4.5, 18.0 + y as f32, 2.6, 2.0, body);
    a.ellipse(27.5, 17.0 - y as f32 + 2.0, 2.6, 2.0, shade);
    for x in [11, 18] {
        a.rect(x, 11 + y, 3, 4, ink);
        a.set(x, 11 + y, 0xffffff);
    }
    a.rect(8, 16 + y, 3, 2, blush);
    a.rect(21, 16 + y, 3, 2, blush);
    a.ellipse(16.0, 18.0 + y as f32, 2.0, 1.8, ink);
    a.outline(ink);
    a
}

// ---------------------------------------------------------------- scenes

struct Layers {
    back: Art,
    lights: Art,
    front: Art,
}

impl Layers {
    fn new() -> Self {
        Self {
            back: Art::new(160, 90),
            lights: Art::new(160, 90),
            front: Art::new(160, 90),
        }
    }

    /// A dark window in the background and its lit version in the lights.
    fn window(&mut self, x: i32, y: i32, w: i32, h: i32, frame: Colour) {
        self.back.rect(x - 1, y - 1, w + 2, h + 2, frame);
        self.back.rect(x, y, w, h, 0x2a2440);
        self.lights.rect(x, y, w, h, 0xffc558);
        self.lights.rect(x, y, w, h / 3 + 1, 0xffe39a);
        if w > 4 {
            self.lights.rect(x + w / 2, y, 1, h, 0x8a4a2a);
            self.lights.rect(x, y + h / 2, w, 1, 0x8a4a2a);
        }
    }

    fn tufts(&mut self, top: i32, colour: Colour, light: Colour) {
        for x in 0..160 {
            let n = noise(x, 77);
            let centre = (x - 80).abs();
            // Low in the middle so the character stays clear.
            let h = (n % 3) as i32 + if centre > 55 { 2 } else { 0 };
            self.front.rect(x, top - h, 1, 90 - top + h, colour);
            if n.is_multiple_of(7) {
                self.front.set(x, top - h, light);
            }
        }
    }
}

fn house() -> Layers {
    let mut s = Layers::new();
    let b = &mut s.back;
    b.sky(78, &[0x121735, 0x1c2450, 0x2c3566, 0x464478, 0x66507f]);
    b.ridge(
        &[
            (0, 58),
            (22, 47),
            (48, 60),
            (74, 52),
            (104, 63),
            (138, 45),
            (160, 55),
        ],
        0x2a2d55,
        0x3d3c6b,
    );
    for (i, x) in [3, 11, 17, 27, 36, 50, 61, 70, 146, 155]
        .into_iter()
        .enumerate()
    {
        b.pine(
            x,
            72,
            18 + (noise(i as i32, 3) % 12) as i32,
            0x17213a,
            0x2c3d5c,
        );
    }
    b.rect(0, 70, 160, 20, 0x1d3040);
    b.rect(0, 70, 160, 1, 0x35586a);
    b.rect(0, 81, 160, 9, 0x182636);
    for i in 0..140 {
        let (x, y) = ((noise(i, 1) % 160) as i32, 72 + (noise(i, 2) % 17) as i32);
        b.rect(x, y, 2, 1, [0x27435a, 0x14222f][(i % 2) as usize]);
    }
    // Walls, with boards and a shaded side.
    b.rect(92, 48, 46, 31, 0x8a4f5c);
    for y in (52..79).step_by(4) {
        b.rect(92, y, 46, 1, 0x74404f);
    }
    b.rect(128, 48, 10, 31, 0x66384a);
    b.rect(91, 77, 48, 3, 0x4a3a50);
    // Chimney, roof and its tiles.
    b.rect(122, 24, 8, 18, 0x6b4652);
    b.rect(121, 22, 10, 3, 0x8d6470);
    b.tri([(84, 50), (115, 25), (146, 50)], 0x2f2546);
    for y in (31..50).step_by(4) {
        let half = (y - 25) * 31 / 25;
        for x in (115 - half..115 + half).step_by(3) {
            b.rect(x + (y / 4) % 2, y, 2, 1, 0x4a3a68);
        }
    }
    b.line((84, 50), (115, 25), 0x7a68a0);
    b.line((115, 25), (146, 50), 0x57477c);
    b.rect(86, 50, 59, 1, 0x1d1730);
    // Door and porch lamp.
    b.rect(110, 61, 11, 18, 0x3b2234);
    b.rect(111, 62, 9, 17, 0x5c3540);
    b.set(118, 71, 0xffd27a);
    b.rect(108, 79, 15, 2, 0x6a5a6c);
    // Path and puddles.
    for y in 81..90 {
        let w = 8 + (y - 81) * 3;
        b.rect(115 - (y - 81) * 4 - w / 2, y, w, 1, 0x3a3f55);
    }
    for (x, y, w) in [(34, 84, 14), (58, 87, 9), (138, 85, 12)] {
        b.rect(x, y, w, 1, 0x3f5c86);
        b.rect(x + 2, y + 1, w - 4, 1, 0x2e4568);
    }
    s.window(97, 57, 9, 10, 0x3b2234);
    s.window(125, 57, 9, 10, 0x3b2234);
    s.window(112, 38, 7, 7, 0x1d1730);
    s.lights.rect(123, 61, 1, 1, 0xffc558);
    s.lights.rect(107, 63, 2, 3, 0xffe39a);
    for (x, w) in [(97, 9), (125, 9)] {
        for i in 0..w {
            if i % 2 == 0 {
                s.lights.set(x + i, 82 + i % 3, 0x9a7446);
                s.lights.set(x + i, 85, 0x6c5442);
            }
        }
    }
    s.tufts(88, 0x0e1826, 0x2c4a52);
    let f = &mut s.front;
    for x in (2..40).step_by(8) {
        f.rect(x, 78, 2, 12, 0x2e2436);
        f.set(x, 77, 0x5a4a60);
    }
    f.rect(0, 80, 41, 1, 0x3d3148);
    f.rect(0, 84, 41, 1, 0x3d3148);
    s
}

fn castle() -> Layers {
    let mut s = Layers::new();
    let b = &mut s.back;
    b.sky(72, &[0x070a1f, 0x0d1334, 0x17204c, 0x28306a, 0x45427f]);
    // Moon with halo and craters.
    b.ellipse(34.0, 40.0, 13.0, 13.0, 0x232a5c);
    b.ellipse(34.0, 40.0, 10.0, 10.0, 0xf4f0d0);
    for (x, y, r) in [(30.0, 36.0, 2.5), (38.0, 42.0, 2.0), (33.0, 45.0, 1.5)] {
        b.ellipse(x, y, r, r, 0xcfc9ac);
    }
    b.ridge(
        &[
            (0, 62),
            (20, 50),
            (38, 63),
            (60, 46),
            (84, 64),
            (120, 52),
            (142, 40),
            (160, 56),
        ],
        0x1c2150,
        0x565a96,
    );
    // The hill under the castle.
    b.ridge(
        &[
            (0, 76),
            (40, 72),
            (72, 58),
            (86, 55),
            (136, 55),
            (150, 66),
            (160, 68),
        ],
        0x131a33,
        0x3b4470,
    );
    let (stone, dark, lit) = (0x3a3f63, 0x272b49, 0x565c86);
    // Keep, side towers and wall.
    b.rect(100, 26, 22, 30, stone);
    b.rect(115, 26, 7, 30, dark);
    b.tri([(97, 26), (111, 8), (125, 26)], 0x5a2f55);
    b.tri([(111, 8), (125, 26), (115, 26)], 0x3f2040);
    b.line((111, 8), (111, 2), lit);
    b.tri([(112, 2), (119, 4), (112, 6)], 0xd8495c);
    for x in [82, 130] {
        b.rect(x, 34, 12, 23, stone);
        b.rect(x + 8, 34, 4, 23, dark);
        b.tri([(x - 2, 34), (x + 6, 20), (x + 14, 34)], 0x5a2f55);
        b.line((x + 6, 20), (x + 6, 16), lit);
        b.tri([(x + 7, 16), (x + 12, 17), (x + 7, 19)], 0xd8495c);
    }
    b.rect(94, 43, 36, 14, stone);
    for x in (94..130).step_by(5) {
        b.rect(x, 40, 3, 3, stone);
    }
    for i in 0..90 {
        let (x, y) = (
            83 + (noise(i, 4) % 56) as i32,
            35 + (noise(i, 5) % 21) as i32,
        );
        if b.0.get_pixel(x as u32, y as u32) == &rgba(stone) {
            b.rect(x, y, 2, 1, [lit, dark][(i % 2) as usize]);
        }
    }
    // Gate.
    b.ellipse(112.0, 49.0, 6.0, 6.0, dark);
    b.rect(106, 49, 12, 8, dark);
    b.ellipse(112.0, 50.0, 4.5, 4.5, 0x140f22);
    b.rect(108, 50, 9, 7, 0x140f22);
    for x in [109, 112, 115] {
        b.rect(x, 47, 1, 10, 0x3a2c30);
    }
    // Winding road down to the foreground.
    for y in 57..80 {
        let t = (y - 57) as f32 / 23.0;
        let x = 112.0 - 36.0 * t + (t * 6.0).sin() * 7.0;
        let w = 3 + (t * 14.0) as i32;
        b.rect(x as i32 - w / 2, y, w, 1, 0x4a4668);
    }
    b.rect(0, 80, 160, 10, 0x151c30);
    b.rect(0, 80, 160, 1, 0x39486a);
    for i in 0..110 {
        let (x, y) = ((noise(i, 8) % 160) as i32, 81 + (noise(i, 9) % 9) as i32);
        b.rect(x, y, 2, 1, [0x223050, 0x0f1524][(i % 2) as usize]);
    }
    for (x, h) in [(6, 26), (15, 18), (150, 22), (157, 30), (52, 14), (61, 10)] {
        b.pine(x, 80, h, 0x0b1222, 0x273660);
    }
    s.window(108, 31, 3, 5, dark);
    s.window(87, 39, 2, 4, dark);
    s.window(135, 39, 2, 4, dark);
    s.window(99, 46, 2, 3, dark);
    s.window(123, 46, 2, 3, dark);
    // Torches by the gate and along the road.
    for (x, y) in [(103, 51), (120, 51), (60, 76), (100, 70)] {
        s.back.rect(x, y, 1, 5, 0x4a3428);
        s.lights
            .ellipse(x as f32 + 0.5, y as f32 - 1.0, 1.8, 2.5, 0xff8a2a);
        s.lights.rect(x, y - 2, 1, 3, 0xffe27a);
        s.lights.rect(x - 2, y + 5, 5, 1, 0x7a4a3a);
    }
    s.tufts(88, 0x070b16, 0x25345a);
    let f = &mut s.front;
    f.ellipse(8.0, 89.0, 16.0, 8.0, 0x0a0e1c);
    f.ellipse(152.0, 90.0, 18.0, 9.0, 0x0a0e1c);
    f.ellipse(6.0, 85.0, 8.0, 2.0, 0x1b2440);
    f.ellipse(150.0, 85.0, 9.0, 2.0, 0x1b2440);
    s
}

fn city() -> Layers {
    let mut s = Layers::new();
    let b = &mut s.back;
    b.sky(74, &[0x0f0a26, 0x22114a, 0x451b66, 0x7b2a72, 0xc04a76]);
    // Striped retro sun.
    b.ellipse(64.0, 54.0, 17.0, 17.0, 0xff8a6a);
    b.ellipse(64.0, 50.0, 14.0, 11.0, 0xffb46e);
    for (y, h) in [(52, 1), (56, 1), (60, 2), (65, 3)] {
        b.rect(46, y, 37, h, 0xa03a74);
    }
    // Far skyline, then the near one.
    let mut x = 0;
    let mut i = 0;
    while x < 160 {
        let w = 8 + (noise(i, 11) % 9) as i32;
        let h = 16 + (noise(i, 12) % 24) as i32;
        b.rect(x, 74 - h, w, h, 0x34184f);
        b.rect(x, 74 - h, w, 1, 0x582a6c);
        for wy in (77 - h..70).step_by(4) {
            for wx in (x + 2..x + w - 1).step_by(3) {
                if noise(wx, wy).is_multiple_of(6) {
                    b.set(wx, wy, 0xd98ab0);
                }
            }
        }
        x += w + (noise(i, 13) % 3) as i32;
        i += 1;
    }
    for (x, y, w) in [
        (0, 30, 22),
        (24, 48, 18),
        (96, 36, 20),
        (118, 22, 22),
        (142, 44, 18),
    ] {
        b.rect(x, y, w, 76 - y, 0x170d2e);
        b.rect(x, y, 1, 76 - y, 0x3a2260);
        b.rect(x, y, w, 1, 0x4a2c74);
        b.rect(x + w / 2, y - 6, 1, 6, 0x4a2c74);
        for wy in (y + 4..70).step_by(5) {
            for wx in (x + 3..x + w - 2).step_by(4) {
                b.rect(wx, wy, 2, 2, 0x261744);
                match noise(wx, wy) % 7 {
                    0 => s.lights.rect(wx, wy, 2, 2, 0xffd479),
                    1 => s.lights.rect(wx, wy, 2, 2, 0x6fe8ff),
                    _ => {}
                }
            }
        }
    }
    // Neon signs: dim tubes always, bright ones in the lights.
    let (pink, cyan, gold) = (0xff4fc3, 0x43f0ff, 0xffe066);
    let sign = |s: &mut Layers, x: i32, y: i32, w: i32, h: i32, c: Colour| {
        let dim = (c >> 1) & 0x7f7f7f;
        for layer_colour in [(true, dim), (false, c)] {
            let art = if layer_colour.0 {
                &mut s.back
            } else {
                &mut s.lights
            };
            let c = layer_colour.1;
            art.rect(x, y, w, 1, c);
            art.rect(x, y + h - 1, w, 1, c);
            art.rect(x, y, 1, h, c);
            art.rect(x + w - 1, y, 1, h, c);
            for gy in (y + 2..y + h - 2).step_by(4) {
                for gx in (x + 2..x + w - 2).step_by(4) {
                    // Made-up letters, two pixels wide and three tall.
                    let shape = noise(gx, gy);
                    for bit in 0..6 {
                        if shape >> bit & 1 == 1 {
                            art.set(gx + bit % 2, gy + bit / 2, c);
                        }
                    }
                }
            }
        }
    };
    sign(&mut s, 121, 28, 10, 30, pink);
    sign(&mut s, 98, 52, 16, 9, cyan);
    sign(&mut s, 4, 42, 9, 22, cyan);
    sign(&mut s, 26, 58, 14, 8, gold);
    // A music note on the tall building.
    for art in [(&mut s.lights, gold), (&mut s.back, 0x7f7033)] {
        art.0.rect(136, 30, 1, 10, art.1);
        art.0.rect(136, 30, 4, 2, art.1);
        art.0.ellipse(135.0, 40.0, 2.2, 1.8, art.1);
    }
    // Pavement and wet street with reflections.
    let b = &mut s.back;
    b.rect(0, 74, 160, 16, 0x1b1433);
    b.rect(0, 74, 160, 1, 0x6b3a78);
    b.rect(0, 82, 160, 1, 0x4a2c60);
    for x in (0..160).step_by(14) {
        b.rect(x, 78, 1, 4, 0x2e2250);
    }
    for (x, w, c) in [
        (121, 10, pink),
        (98, 16, cyan),
        (4, 9, cyan),
        (26, 14, gold),
        (52, 24, 0xff8a6a),
    ] {
        for y in (84..90).step_by(2) {
            let shift = (noise(x, y) % 3) as i32;
            s.back.rect(x + shift, y, w - 3, 1, (c >> 2) & 0x3f3f3f);
            s.lights
                .rect(x + shift + 2, y, w / 2, 1, (c >> 1) & 0x7f7f7f);
        }
    }
    let f = &mut s.front;
    for x in [14, 147] {
        f.rect(x, 52, 2, 38, 0x07040f);
        f.rect(x - 3, 51, 8, 2, 0x07040f);
        f.rect(x - 3, 53, 3, 2, 0xfff0b0);
    }
    f.rect(0, 88, 160, 2, 0x07040f);
    for x in (3..160).step_by(11) {
        f.rect(x, 86, 2, 3, 0x07040f);
    }
    s
}

fn main() -> Result<(), Box<dyn Error>> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let header = |name: &str| {
        format!("name = \"{name}\"\nauthor = \"placeholder\"\nlicense = \"GPL-3.0-or-later\"\n")
    };

    let cat = assets.join("sprites/gato");
    fs::create_dir_all(&cat)?;
    strip((0..8).map(cat_idle).collect())
        .0
        .save(cat.join("idle.png"))?;
    strip((0..8).map(cat_dance).collect())
        .0
        .save(cat.join("dance.png"))?;
    strip((0..2).map(cat_sleep).collect())
        .0
        .save(cat.join("sleep.png"))?;
    strip((0..2).map(cat_offline).collect())
        .0
        .save(cat.join("offline.png"))?;
    let toml = header("Gato")
        + "tags = [\"animales\"]\n\n[dance]\nbeats = 4\n\n[sleep]\nfps = 1\n\n[offline]\nfps = 2\n";
    fs::write(cat.join("sprite.toml"), toml)?;
    strip((0..4).map(ghost).collect())
        .0
        .save(assets.join("sprites/fantasma.png"))?;

    let scenes = [
        (
            "casa-lluvia",
            "Casa bajo la lluvia",
            house(),
            "tags = [\"noche\", \"tranquilo\"]\neffects = [\"rain\"]\nground = 83\n\n[lights]\nreact = \"bass\"\n",
        ),
        (
            "castillo-noche",
            "Castillo de noche",
            castle(),
            "tags = [\"noche\", \"fantasia\"]\neffects = [\"stars\", \"fireflies\"]\nground = 84\n\n[lights]\nreact = \"flicker\"\n",
        ),
        (
            "ciudad-neon",
            "Ciudad neón",
            city(),
            "tags = [\"noche\", \"ciudad\"]\neffects = [\"fog\", \"rain\"]\nground = 82\n\n[lights]\nreact = \"beat\"\n",
        ),
    ];
    for (folder, name, layers, rest) in scenes {
        let dir = assets.join("scenes").join(folder);
        fs::create_dir_all(&dir)?;
        layers.back.0.save(dir.join("background.png"))?;
        layers.lights.0.save(dir.join("lights.png"))?;
        layers.front.0.save(dir.join("foreground.png"))?;
        fs::write(dir.join("scene.toml"), header(name) + rest)?;
    }
    Ok(())
}
