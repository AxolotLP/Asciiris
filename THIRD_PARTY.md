# Third-party components

The license in `LICENSE` covers only the code of Asciiris. The downloads also contain these separate components
under their own licenses:

| Component | License | Source code |
|---|---|---|
| FFmpeg 9.0.2 (with x264 and others) | GPL 3 or later | see below |
| Rust crates (egui, winit, image, rayon and others) | mostly MIT or Apache 2.0 | list and license texts in the folder `licenses/crates` |
| Liberation Mono | SIL OFL 1.1 | <https://github.com/liberationfonts/liberation-fonts> |

## FFmpeg

FFmpeg is shipped unmodified as a separate program that the app merely calls.
It is free software under the GNU General Public License, version 3 or later (`licenses/GPL-3.0.txt`),
and comes without any warranty.

The source code is attached to every release next to the downloads:

| Download | FFmpeg source code | Linked libraries |
|---|---|---|
| Linux | `ffmpeg-2a571b6068-source.tar.gz` ([commit](https://github.com/FFmpeg/FFmpeg/tree/2a571b6068)) | build scripts and sources: [BtbN](https://github.com/BtbN/FFmpeg-Builds) |
| Windows | `ffmpeg-9.0.2.tar.xz` | build scripts and sources: [gyan.dev](https://www.gyan.dev/ffmpeg/builds/) |
| macOS | `ffmpeg-9.0.2.tar.xz` | `x264-b35605ac.tar.gz` and `dav1d-1.6.0.tar.xz`, built with `packaging/ffmpeg-macos.sh` |

Set the environment variable `ASCII_FFMPEG=/path/to/ffmpeg` to make the app use a different FFmpeg.

The license texts are in every download:

- Linux: run `./Asciiris-x86_64.AppImage --appimage-extract` and look into `usr/share/licenses`
- Windows: folder `licenses` next to the installed program
- macOS: `Asciiris.app/Contents/Resources/licenses`
