//! Sends pictures to the virtual camera of OBS Studio (Windows and macOS).
use rayon::prelude::*;

use crate::convert::Rgb;

#[cfg_attr(windows, path = "feed_windows.rs")]
#[cfg_attr(target_os = "macos", path = "feed_macos.rs")]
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

    /// Needs OBS Studio. Another program reads what we send
    #[test]
    #[ignore = "needs OBS Studio"]
    fn other_programs_see_the_picture() {
        use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
        assert!(exists(), "OBS Virtual Camera is not installed");
        let (w, h) = (1280, 720);
        let mut feed = Feed::open((w, h)).unwrap();
        assert!(Feed::open((w, h)).is_err(), "only one may send");
        let im = Rgb {
            w,
            h,
            data: [200, 60, 20].repeat(w * h),
        };
        let stop = AtomicBool::new(false);
        let out = std::thread::scope(|s| {
            s.spawn(|| {
                while !stop.load(Relaxed) {
                    feed.push(&im).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(33));
                }
            });
            let mut cmd = crate::system::ffmpeg();
            cmd.args(["-nostdin", "-v", "error", "-f", "dshow", "-t", "3"])
                .args(["-i", "video=OBS Virtual Camera"])
                .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
            let out = cmd.output().unwrap();
            stop.store(true, Relaxed);
            out
        });
        let errors = String::from_utf8_lossy(&out.stderr);
        let size = w * h * 3;
        assert!(out.stdout.len() >= size * 30, "{errors}");
        let last = &out.stdout[out.stdout.len() - size..];
        let middle = &last[size / 2 + w * 3 / 2..][..3];
        for (got, want) in middle.iter().zip([200i32, 60, 20]) {
            // The color matrix is up to the reader
            assert!((i32::from(*got) - want).abs() < 25, "{middle:?}");
        }
    }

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
