//! Sends pictures to the virtual camera of OBS Studio (macOS).
use rayon::prelude::*;

use crate::convert::Rgb;

mod target;
pub use target::{Feed, exists};

/// One half of an NV12 picture: brightness, or color at half the size
struct Plane<'a> {
    data: &'a mut [u8],
    /// Bytes per line, may be more than the picture needs
    stride: usize,
}

/// Converts to NV12 (BT.709, limited range). Width and height have to be even
fn nv12(im: &Rgb, y: Plane, uv: Plane) {
    let line = im.w * 3;
    y.data
        .par_chunks_mut(y.stride)
        .zip(im.data.par_chunks_exact(line))
        .for_each(|(out, rgb)| {
            for (o, p) in out.iter_mut().zip(rgb.chunks_exact(3)) {
                let [r, g, b] = [p[0], p[1], p[2]].map(i32::from);
                *o = ((47 * r + 157 * g + 16 * b + 128) / 256 + 16) as u8;
            }
        });
    uv.data
        .par_chunks_mut(uv.stride)
        .zip(im.data.par_chunks_exact(line * 2))
        .for_each(|(out, rgb)| {
            let (a, b) = rgb.split_at(line);
            let pairs = a.chunks_exact(6).zip(b.chunks_exact(6));
            for (o, (a, b)) in out.chunks_exact_mut(2).zip(pairs) {
                // Sum of the four pixels
                let sum = |i: usize| [a[i], a[i + 3], b[i], b[i + 3]].map(i32::from);
                let [r, g, b] = [0, 1, 2].map(|i| sum(i).iter().sum::<i32>());
                o[0] = ((-26 * r - 86 * g + 112 * b + 512) / 1024 + 128) as u8;
                o[1] = ((112 * r - 102 * g - 10 * b + 512) / 1024 + 128) as u8;
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        for (rgb, want) in [
            ([0, 0, 0], [16, 128, 128]),
            ([255, 255, 255], [235, 128, 128]),
            ([255, 0, 0], [63, 102, 240]),
            ([0, 0, 255], [32, 240, 118]),
        ] {
            let im = Rgb {
                w: 4,
                h: 2,
                data: rgb.repeat(8),
            };
            let (mut y, mut uv) = ([0; 12], [0; 6]);
            nv12(
                &im,
                Plane {
                    data: &mut y,
                    stride: 6,
                },
                Plane {
                    data: &mut uv,
                    stride: 6,
                },
            );
            for (got, want) in [y[0], uv[0], uv[1]].into_iter().zip(want) {
                assert!((i32::from(got) - want).abs() <= 1, "{rgb:?} {got} {want}");
            }
            assert_eq!(y[4], 0, "nothing is written beside the picture");
        }
    }
}
