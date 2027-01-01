//! Turns pixels into characters, without files or interface.
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use rayon::prelude::*;

const FONT: &[u8] = include_bytes!("../assets/LiberationMono-Bold.ttf");
/// Line height relative to character width
const LINE: f64 = 1.7;

/// Standard, detailed, blocks, binary
pub const CHARSETS: [&str; 4] = [
    " .:-=+*#%@",
    " .'`^\",:;Il!i><~+_-?][}{1)(|/tfjrxnuvczXYUJCLQ0OZmwqpdbkhao*#MW&8%B@$",
    " ░▒▓█",
    " 01",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub cols: u32,
    pub charset: String,
    /// None = original colors
    pub color: Option<[u8; 3]>,
    pub light_bg: bool,
    pub invert: bool,
    /// Stretch contrast automatically
    pub auto: bool,
    /// -100..=100
    pub brightness: i32,
    /// -100..=100
    pub contrast: i32,
    /// Size of the finished picture in pixels
    pub size: (usize, usize),
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            cols: 140,
            charset: CHARSETS[0].into(),
            color: None,
            light_bg: false,
            invert: false,
            auto: true,
            brightness: 0,
            contrast: 0,
            size: (1280, 720),
        }
    }
}

/// RGB image with 8 bits per channel
#[derive(Clone, Debug, PartialEq)]
pub struct Rgb {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

/// Characters sorted by coverage
pub struct Glyphs {
    pub chars: Vec<char>,
    /// Coverage of every pixel, once per color channel. Empty for characters without ink
    tiles: Vec<Vec<u8>>,
    cover: Vec<f32>,
}

type GlyphCache = Mutex<HashMap<(String, u32), Arc<Glyphs>>>;
static CACHE: LazyLock<GlyphCache> = LazyLock::new(Default::default);

fn cell_height(cell_w: u32) -> u32 {
    ((f64::from(cell_w) * LINE).round() as u32).max(2)
}

fn draw_tile(font: &FontRef, c: char, cell_w: u32, cell_h: u32) -> Vec<u8> {
    let (w, h) = (cell_w as usize, cell_h as usize);
    // Fill the whole cell so there are no gaps between blocks
    let block = match c {
        '░' => Some(64),
        '▒' => Some(128),
        '▓' => Some(191),
        '█' => Some(255),
        _ => None,
    };
    if let Some(v) = block {
        return vec![v; w * h];
    }
    let mut tile = vec![0u8; w * h];
    let em = cell_w as f32 / 0.6;
    let units = font.units_per_em().unwrap_or(2048.0);
    let scale = PxScale::from(em * font.height_unscaled() / units);
    let scaled = font.as_scaled(scale);
    let top = ((cell_h as f32 - scaled.height()) / 2.0).round();
    let glyph = font
        .glyph_id(c)
        .with_scale_and_position(scale, point(0.0, top + scaled.ascent().round()));
    if let Some(outline) = font.outline_glyph(glyph) {
        let b = outline.px_bounds();
        outline.draw(|x, y, a| {
            let (px, py) = (x as i32 + b.min.x as i32, y as i32 + b.min.y as i32);
            if (0..w as i32).contains(&px) && (0..h as i32).contains(&py) {
                tile[py as usize * w + px as usize] = (a.min(1.0) * 255.0).round() as u8;
            }
        });
    }
    tile
}

fn channels(tile: &[u8]) -> Vec<u8> {
    if tile.iter().all(|&a| a == 0) {
        return Vec::new();
    }
    tile.iter().flat_map(|&a| [a; 3]).collect()
}

/// Mixes the color of a character with the background, both already as distance from it
fn blend(out: &mut [u8], color: &[u8], cover: &[u8], bg: u8) {
    for ((o, &c), &a) in out.iter_mut().zip(color).zip(cover) {
        let v = u16::from(c) * u16::from(a);
        // The same as v / 255
        *o = bg ^ ((v + 1 + (v >> 8)) >> 8) as u8;
    }
}

pub fn glyphs(charset: &str, cell_w: u32) -> Arc<Glyphs> {
    let key = (charset.to_owned(), cell_w);
    let mut cache = CACHE.lock().unwrap();
    if let Some(g) = cache.get(&key) {
        return g.clone();
    }
    let mut chars: Vec<char> = Vec::new();
    for c in charset.chars().filter(|c| !c.is_control()) {
        if !chars.contains(&c) {
            chars.push(c);
        }
    }
    if chars.is_empty() || chars == [' '] {
        chars = vec![' ', '@'];
    } else if chars.len() == 1 {
        chars.insert(0, ' ');
    }
    let font = FontRef::try_from_slice(FONT).expect("built-in font is valid");
    let cell_h = cell_height(cell_w);
    let mut all: Vec<(char, Vec<u8>, f32)> = chars
        .into_iter()
        .map(|c| {
            let tile = draw_tile(&font, c, cell_w, cell_h);
            let sum: u32 = tile.iter().map(|&v| u32::from(v)).sum();
            let cover = sum as f32 / (tile.len() as f32 * 255.0);
            (c, tile, cover)
        })
        .collect();
    all.sort_by(|a, b| a.2.total_cmp(&b.2));
    let (lo, hi) = (all[0].2, all[all.len() - 1].2);
    let span = if hi > lo { hi - lo } else { 1.0 };
    let g = Arc::new(Glyphs {
        cover: all.iter().map(|g| (g.2 - lo) / span).collect(),
        chars: all.iter().map(|g| g.0).collect(),
        tiles: all.into_iter().map(|g| channels(&g.1)).collect(),
    });
    if cache.len() >= 16 {
        cache.clear();
    }
    cache.insert(key, g.clone());
    g
}

/// Character width, columns and rows. The grid covers the picture completely, so it may stick out a little
fn grid(s: &Settings) -> (u32, usize, usize) {
    let cell_w = ((s.size.0 as f64 / f64::from(s.cols.max(1))).round() as u32).max(3);
    let cell_h = cell_height(cell_w) as usize;
    let cols = s.size.0.div_ceil(cell_w as usize);
    (cell_w, cols, s.size.1.div_ceil(cell_h))
}

fn luma(p: &[u8]) -> f32 {
    (f32::from(p[0]) * 0.2126 + f32::from(p[1]) * 0.7152 + f32::from(p[2]) * 0.0722) / 255.0
}

/// Black and white point (0..1)
pub type Levels = (f32, f32);

pub fn find_levels(cells: &Rgb, s: &Settings) -> Levels {
    if !s.auto {
        return (0.0, 1.0);
    }
    let mut l: Vec<f32> = cells.data.chunks_exact(3).map(luma).collect();
    let mut at = |q: f32| {
        let i = ((l.len() - 1) as f32 * q).round() as usize;
        *l.select_nth_unstable_by(i, f32::total_cmp).1
    };
    let (lo, hi) = (at(0.01), at(0.99));
    // Do not exaggerate nearly uniform images
    let hi = (hi + (0.25 - (hi - lo)).max(0.0)).min(1.0);
    (lo.min(hi - 0.25).max(0.0), hi)
}

/// Values smoothed over time so videos do not flicker
pub fn smooth_levels(old: Option<Levels>, new: Levels) -> Levels {
    old.map_or(new, |o| {
        (o.0 + (new.0 - o.0) * 0.15, o.1 + (new.1 - o.1) * 0.15)
    })
}

/// Maps a pixel to the character with the closest coverage
fn glyph_index(g: &Glyphs, s: &Settings, levels: Levels, p: &[u8]) -> usize {
    let c = s.contrast as f32;
    let k = 1.0 + if c > 0.0 { c / 50.0 } else { c / 125.0 };
    let l = (luma(p) - levels.0) / (levels.1 - levels.0);
    let l = ((l - 0.5) * k + 0.5 + s.brightness as f32 / 200.0).clamp(0.0, 1.0);
    let ink = if s.light_bg != s.invert { 1.0 - l } else { l };
    let i = g.cover.partition_point(|&c| c < ink);
    if i == 0 {
        0
    } else if i == g.cover.len() || ink - g.cover[i - 1] <= g.cover[i] - ink {
        i - 1
    } else {
        i
    }
}

/// Turns cell colors (one pixel per character) into the finished picture
pub fn render(cells: &Rgb, s: &Settings, levels: Levels) -> Rgb {
    let cell_w = grid(s).0;
    let g = glyphs(&s.charset, cell_w);
    let (cw, ch) = (cell_w as usize, cell_height(cell_w) as usize);
    let (w, h) = (cells.w * cw, cells.h * ch);
    let bg = if s.light_bg { 255u8 } else { 0 };
    let mut out = vec![bg; w * h * 3];
    // Characters cover only part of the area: brighten the colors, depending on the brightest channel
    let brighter: [f32; 256] = std::array::from_fn(|peak| {
        let peak = peak.max(1) as f32;
        (peak / 255.0 / levels.1).min(1.0).powf(0.4) * 255.0 / peak
    });
    let line = |(row, line): (&[u8], &mut [u8])| {
        let mut ink = vec![0; cw * 3];
        for (col, p) in row.chunks_exact(3).enumerate() {
            let tile = &g.tiles[glyph_index(&g, s, levels, p)];
            if tile.is_empty() {
                continue;
            }
            let color = s.color.unwrap_or_else(|| {
                if s.light_bg {
                    return [p[0], p[1], p[2]];
                }
                let k = brighter[usize::from(p[0].max(p[1]).max(p[2]))];
                [0, 1, 2].map(|i| (f32::from(p[i]) * k).min(255.0) as u8)
            });
            for px in ink.chunks_exact_mut(3) {
                px.copy_from_slice(&color.map(|c| c ^ bg));
            }
            for (y, cover) in tile.chunks_exact(cw * 3).enumerate() {
                let start = (y * w + col * cw) * 3;
                blend(&mut line[start..start + cw * 3], &ink, cover, bg);
            }
        }
    };
    cells
        .data
        .par_chunks_exact(cells.w * 3)
        .zip(out.par_chunks_exact_mut(w * ch * 3))
        .for_each(line);
    crop(Rgb { w, h, data: out }, s.size)
}

/// Cuts out the center
fn crop(im: Rgb, (w, h): (usize, usize)) -> Rgb {
    if (im.w, im.h) == (w, h) {
        return im;
    }
    let (x, y) = ((im.w - w) / 2, (im.h - h) / 2);
    let mut data = Vec::with_capacity(w * h * 3);
    for line in im.data.chunks_exact(im.w * 3).skip(y).take(h) {
        data.extend_from_slice(&line[x * 3..(x + w) * 3]);
    }
    Rgb { w, h, data }
}

fn weights(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = from as f64 / to as f64;
    (0..to)
        .map(|i| {
            let (a, b) = (i as f64 * scale, (i + 1) as f64 * scale);
            let first = (a.floor() as usize).min(from - 1);
            let last = (b.ceil() as usize).clamp(first + 1, from);
            let part = |p: usize| ((p + 1) as f64).min(b) - (p as f64).max(a);
            let w = (first..last).map(|p| (part(p) / scale).max(0.0) as f32);
            (first, w.collect())
        })
        .collect()
}

/// Resizes, every target pixel is the mean of its area
pub fn resize(src: &Rgb, w: usize, h: usize) -> Rgb {
    let (w, h) = (w.max(1), h.max(1));
    if (w, h) == (src.w, src.h) {
        return src.clone();
    }
    let (wx, wy) = (weights(src.w, w), weights(src.h, h));
    let mut wide = vec![0f32; w * src.h * 3];
    wide.par_chunks_mut(w * 3)
        .zip(src.data.par_chunks(src.w * 3))
        .for_each(|(out, line)| {
            for (o, (first, ws)) in out.chunks_exact_mut(3).zip(&wx) {
                for (p, k) in line[first * 3..].chunks_exact(3).zip(ws) {
                    for i in 0..3 {
                        o[i] += f32::from(p[i]) * k;
                    }
                }
            }
        });
    let mut data = vec![0u8; w * h * 3];
    data.par_chunks_mut(w * 3)
        .zip(&wy)
        .for_each(|(out, (first, ws))| {
            let mut sum = vec![0f32; w * 3];
            for (line, k) in wide[first * w * 3..].chunks_exact(w * 3).zip(ws) {
                for (s, v) in sum.iter_mut().zip(line) {
                    *s += v * k;
                }
            }
            for (o, s) in out.iter_mut().zip(&sum) {
                *o = (s + 0.5) as u8;
            }
        });
    Rgb { w, h, data }
}

/// Mean color for every character
pub fn cells(im: &Rgb, s: &Settings) -> Rgb {
    let (_, cols, rows) = grid(s);
    resize(im, cols, rows)
}

pub fn text(cells: &Rgb, s: &Settings, levels: Levels) -> String {
    let g = glyphs(&s.charset, grid(s).0);
    let mut text = String::new();
    for row in cells.data.chunks_exact(cells.w * 3) {
        let line: String = row
            .chunks_exact(3)
            .map(|p| g.chars[glyph_index(&g, s, levels, p)])
            .collect();
        text.push_str(line.trim_end());
        text.push('\n');
    }
    text
}

pub fn mirror(im: &mut Rgb) {
    im.data.par_chunks_exact_mut(im.w * 3).for_each(|line| {
        for x in 0..im.w / 2 {
            for i in 0..3 {
                line.swap(x * 3 + i, (im.w - 1 - x) * 3 + i);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_image(im: &Rgb, s: &Settings) -> Rgb {
        let c = cells(im, s);
        render(&c, s, find_levels(&c, s))
    }

    fn image_text(im: &Rgb, s: &Settings) -> String {
        let c = cells(im, s);
        text(&c, s, find_levels(&c, s))
    }

    #[test]
    fn exact_size() {
        for (cols, size) in [(40, (1280, 720)), (99, (1280, 720)), (240, (1920, 1080))] {
            let s = Settings {
                cols,
                size,
                ..Default::default()
            };
            let out = render_image(&gradient(64, 36), &s);
            assert_eq!((out.w, out.h), size);
            assert_eq!(out.data.len(), size.0 * size.1 * 3);
        }
    }

    #[test]
    fn mirror_swaps_sides() {
        let mut im = gradient(5, 2);
        mirror(&mut im);
        assert_eq!(im.data[0], 255);
        assert_eq!(im.data[12], 0);
    }

    fn gradient(w: usize, h: usize) -> Rgb {
        let data = (0..w * h)
            .flat_map(|i| [(i % w * 255 / (w - 1)) as u8; 3])
            .collect();
        Rgb { w, h, data }
    }

    #[test]
    fn resize_keeps_mean() {
        let im = gradient(301, 97);
        let mean =
            |r: &Rgb| r.data.iter().map(|&v| f64::from(v)).sum::<f64>() / r.data.len() as f64;
        for (w, h) in [(40, 13), (1, 1), (301, 50), (700, 200)] {
            let r = resize(&im, w, h);
            assert_eq!(r.data.len(), w * h * 3);
            assert!((mean(&r) - mean(&im)).abs() < 1.0, "{w}x{h}");
        }
    }

    #[test]
    fn brighter_means_denser() {
        let im = gradient(400, 100);
        let mut s = Settings {
            cols: 40,
            ..Default::default()
        };
        let line = image_text(&im, &s).lines().next().unwrap().to_owned();
        assert!(line.starts_with(' ') && line.ends_with('@'), "{line:?}");
        s.invert = true;
        assert!(image_text(&im, &s).starts_with('@'));
        s.light_bg = true;
        assert!(image_text(&im, &s).starts_with(' '));
    }

    #[test]
    fn odd_charsets_do_not_crash() {
        for set in ["", " ", "x", "\n", "ab", "😀 é"] {
            let s = Settings {
                charset: set.into(),
                cols: 40,
                ..Default::default()
            };
            let out = render_image(&gradient(50, 50), &s);
            assert_eq!(out.data.len(), out.w * out.h * 3);
        }
    }

    #[test]
    fn colors_and_backgrounds() {
        let im = Rgb {
            w: 8,
            h: 8,
            data: vec![255; 8 * 8 * 3],
        };
        let mut s = Settings {
            charset: " █".into(),
            color: Some([0, 255, 90]),
            ..Default::default()
        };
        assert_eq!(render_image(&im, &s).data[..3], [0, 255, 90]);
        s.light_bg = true;
        assert_eq!(render_image(&im, &s).data[..3], [255, 255, 255]);
    }
}
