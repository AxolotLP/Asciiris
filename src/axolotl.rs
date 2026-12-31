//! Built-in test picture: a waving axolotl, for trying the app without a camera.
use rayon::prelude::*;

use crate::convert::Rgb;

type P = (f32, f32);

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 1 inside, 0 outside, with a soft edge
fn ellipse(p: P, c: P, r: P) -> f32 {
    let d = ((p.0 - c.0) / r.0).hypot((p.1 - c.1) / r.1);
    1.0 - smooth(0.97, 1.03, d)
}

/// Line that gets thinner towards its end; also returns the position along it
fn stroke(p: P, a: P, b: P, thick: f32, thin: f32) -> (f32, f32) {
    let (d, q) = ((b.0 - a.0, b.1 - a.1), (p.0 - a.0, p.1 - a.1));
    let t = ((q.0 * d.0 + q.1 * d.1) / (d.0 * d.0 + d.1 * d.1)).clamp(0.0, 1.0);
    let dist = (q.0 - d.0 * t).hypot(q.1 - d.1 * t);
    let r = thick + (thin - thick) * t;
    (1.0 - smooth(r - 0.008, r + 0.008, dist), t)
}

fn mix(a: &mut [f32; 3], b: [f32; 3], k: f32) {
    for i in 0..3 {
        a[i] += (b[i] - a[i]) * k;
    }
}

const SKIN: [f32; 3] = [1.0, 0.62, 0.72];
const GILL: [f32; 3] = [0.95, 0.12, 0.38];
const DARK: [f32; 3] = [0.05, 0.02, 0.06];

/// Color at a position, x and y point right and down, the height is -1..1
fn color(p: P, t: f32) -> [f32; 3] {
    // Water with light from above and rising bubbles
    let ray = ((p.0 * 3.0 + p.1 * 0.8 + t * 0.4).sin() * (p.0 * 5.3 - t * 0.3).sin()).max(0.0);
    let k = (1.0 - p.1) * 0.5;
    let mut c = [0.0, 0.10 + 0.22 * k, 0.24 + 0.34 * k].map(|v| v + ray * 0.10 * k);
    for i in 0..9u8 {
        let n = f32::from(i);
        let x = (n * 2.399).sin() * 1.65 + (t * 0.9 + n).sin() * 0.03;
        let y = 1.1 - (t * (0.16 + n * 0.013) + n * 0.37).rem_euclid(1.0) * 2.2;
        let r = 0.022 + 0.006 * (n % 4.0);
        let d = (p.0 - x).hypot(p.1 - y);
        let ring = 1.0 - smooth(0.0, 0.012, (d - r).abs());
        mix(&mut c, [0.7, 0.95, 1.0], ring * 0.8);
    }
    let sway = (t * 1.1).sin() * 0.05;
    let bob = (t * 1.7).sin() * 0.025;
    let head = (sway, -0.12 + bob);
    // Body
    let body = (sway * 0.5, 0.85 + bob * 0.5);
    let k = ellipse(p, body, (0.50, 0.62));
    mix(&mut c, SKIN.map(|v| v * 0.80), k);
    mix(
        &mut c,
        [1.0, 0.82, 0.84],
        ellipse(p, (body.0, body.1 + 0.05), (0.30, 0.48)),
    );
    // Arms, the right one waves
    let wave = (t * 5.0).sin() * 0.16;
    let elbow = (body.0 + 0.78, 0.55);
    let arms = [
        ((body.0 + 0.36, 0.62), elbow),
        (elbow, (elbow.0 + 0.10 + wave, 0.10)),
        ((body.0 - 0.36, 0.62), (body.0 - 0.72, 0.88)),
    ];
    for (a, b) in arms {
        mix(
            &mut c,
            SKIN.map(|v| v * 0.9),
            stroke(p, a, b, 0.085, 0.07).0,
        );
    }
    let hand = arms[1].1;
    for i in 0..4u8 {
        let a = -1.57 + (f32::from(i) - 1.5) * 0.45 + wave;
        let tip = (hand.0 + a.cos() * 0.17, hand.1 + a.sin() * 0.17);
        mix(&mut c, SKIN, stroke(p, hand, tip, 0.038, 0.026).0);
    }
    // Three feathery gills on each side
    for side in [-1.0, 1.0f32] {
        for i in 0..3u8 {
            let n = f32::from(i);
            let a = -0.85 + n * 0.55 + (t * 2.0 + n * 0.9).sin() * 0.10;
            let (dx, dy) = (a.cos() * side, a.sin());
            let from = (head.0 + side * 0.52, head.1 - 0.12 + n * 0.12);
            let to = (from.0 + dx * 0.52, from.1 + dy * 0.52);
            let (k, along) = stroke(p, from, to, 0.055, 0.02);
            for f in 1..7u8 {
                let s = f32::from(f) / 7.0;
                let q = (from.0 + dx * 0.52 * s, from.1 + dy * 0.52 * s);
                for turn in [-1.0, 1.0f32] {
                    let b = a + turn * 0.95;
                    let len = 0.13 * (1.15 - s * 0.6);
                    let end = (q.0 + b.cos() * side * len, q.1 + b.sin() * len);
                    mix(&mut c, GILL, stroke(p, q, end, 0.016, 0.008).0);
                }
            }
            mix(&mut c, [1.0, 0.35 + along * 0.1, 0.5], k);
        }
    }
    // Head, lit from the upper left
    let k = ellipse(p, head, (0.68, 0.47));
    let light = 1.05 - 0.38 * ((p.0 - head.0 + 0.25).powi(2) + (p.1 - head.1 + 0.25).powi(2));
    mix(&mut c, SKIN.map(|v| v * light), k);
    for side in [-1.0, 1.0f32] {
        let cheek = (head.0 + side * 0.47, head.1 + 0.13);
        mix(
            &mut c,
            [1.0, 0.36, 0.5],
            ellipse(p, cheek, (0.10, 0.065)) * 0.8,
        );
        // Eyes blink every few seconds
        let blink = smooth(0.0, 0.09, ((t + 1.0).rem_euclid(3.7) - 0.12).abs());
        let eye = (head.0 + side * 0.36, head.1 - 0.05);
        mix(&mut c, DARK, ellipse(p, eye, (0.085, 0.012 + 0.09 * blink)));
        let shine = (eye.0 - 0.027, eye.1 - 0.035);
        mix(&mut c, [1.0; 3], ellipse(p, shine, (0.028, 0.03)) * blink);
    }
    // Smile
    let x = (p.0 - head.0) / 0.24;
    let mouth = head.1 + 0.20 - x * x * 0.09;
    if x.abs() < 1.0 {
        let k = 1.0 - smooth(0.012, 0.026, (p.1 - mouth).abs());
        mix(&mut c, [0.45, 0.05, 0.15], k);
    }
    c
}

pub fn draw(w: usize, h: usize, t: f32) -> Rgb {
    let mut data = vec![0; w * h * 3];
    data.par_chunks_exact_mut(w * 3)
        .enumerate()
        .for_each(|(y, line)| {
            for (x, out) in line.chunks_exact_mut(3).enumerate() {
                let scale = 2.0 / h as f32;
                let p = (
                    (x as f32 + 0.5 - w as f32 / 2.0) * scale,
                    (y as f32 + 0.5) * scale - 1.0,
                );
                for (o, v) in out.iter_mut().zip(color(p, t)) {
                    *o = (v.clamp(0.0, 1.0) * 255.0) as u8;
                }
            }
        });
    Rgb { w, h, data }
}
