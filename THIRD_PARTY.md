# Third-party components

The license in `LICENSE` covers only the code of Asciiris. The AppImage also contains these separate components
under their own licenses:

| Component | License | Source code |
|---|---|---|
| FFmpeg 9.0.2 (commit `2a571b6068`, with x264, x265 and others) | GPL 3 or later | see below |
| Rust crates (egui, winit, image, rayon and others) | mostly MIT or Apache 2.0 | list and license texts in the AppImage under `usr/share/licenses/crates` |
| Liberation Mono | SIL OFL 1.1 | <https://github.com/liberationfonts/liberation-fonts> |

## FFmpeg

FFmpeg is shipped unmodified as a separate program that the app merely calls.
It is free software under the GNU General Public License, version 3 or later (`licenses/GPL-3.0.txt`),
and comes without any warranty.

- FFmpeg source code: attached to every release as `ffmpeg-2a571b6068-source.tar.gz` next to the AppImage,
  also available at <https://github.com/FFmpeg/FFmpeg/tree/2a571b6068>
- Build scripts and sources of the linked libraries: <https://github.com/BtbN/FFmpeg-Builds>

Set the environment variable `ASCII_FFMPEG=/path/to/ffmpeg` to make the app use a different FFmpeg.

Run `./Asciiris-x86_64.AppImage --appimage-extract` to unpack the AppImage and read everything in there.
