# Asciiris

Your webcam as live ASCII, also as a virtual camera for Discord, Zoom and others. Runs on Linux (x86_64) as a single
AppImage file.

![Asciiris showing a waving axolotl made of characters](docs/screenshot.png)

## Features

- Live picture from the webcam, a video file or the built-in test picture
- Virtual camera: other programs see you as ASCII
- Take photos (PNG) and record videos (MP4, without sound), or copy the picture as text
- 40 to 240 characters per line, several character sets or your own characters
- Original colors, black and white, Matrix green, amber or a custom color
- Interface in 20 languages: English, Bulgarian, Czech, Danish, Dutch, Finnish, French, German, Greek, Hungarian,
  Italian, Norwegian, Polish, Portuguese, Romanian, Russian, Spanish, Swedish, Turkish and Ukrainian

## Download

Get the AppImage from [Releases](https://github.com/AxolotLP/Asciiris/releases/latest), make it executable and start it:

```sh
chmod +x Asciiris-x86_64.AppImage
./Asciiris-x86_64.AppImage
```

The button "Add to app menu" creates a menu entry, so the app also gets its icon in the task bar.

## Virtual camera

Other programs can only see the ASCII picture through the Linux module `v4l2loopback`. If it is installed, Asciiris
switches it on for you after asking for the administrator password. Then choose "Asciiris" as the camera in the other
program. If the module is missing, install it first, for example:

| System | Package |
|---|---|
| Debian, Ubuntu, Mint | `v4l2loopback-dkms` |
| Arch, Manjaro | `v4l2loopback-dkms` and the headers of your kernel |
| Fedora | `akmod-v4l2loopback` from RPM Fusion |

Asciiris also announces the camera to PipeWire (with `pw-cli`), because some programs such as Discord only look there.

To switch it on by hand: `sudo modprobe v4l2loopback exclusive_caps=1 card_label=Asciiris`

## Status

Asciiris was developed on a computer **without a camera**. The virtual camera works in Discord and has also been
tested as a stand-in for a webcam, but no real webcam has been tried yet. Please
[report](https://github.com/AxolotLP/Asciiris/issues) how it works with yours.

## Building

Asciiris is written in Rust. It calls the bundled FFmpeg to read cameras and videos.

```sh
./build.sh
```

The script downloads Rust, Zig and FFmpeg into `build/` and installs nothing on your system. It needs `bash`, `curl`,
`python3`, `desktop-file-validate` and a C compiler. For development, `cargo run` and `cargo test` are enough,
with `ffmpeg` installed.

### Translations

Every language is a text file in [`lang/`](lang). Corrections by native speakers are welcome.
To add a language, copy `lang/en.txt`, translate it and list it in `src/lang.rs`.

## License

Everyone may use, modify and share Asciiris for free, including commercially. **Condition:** anyone who publishes the
app, a modified version or substantial parts of the code must include a clearly visible link to
<https://github.com/AxolotLP/Asciiris>. This does not apply to images and videos you create with the app.
The text in [LICENSE](LICENSE) is binding.

The AppImage contains FFmpeg (GPL 3 or later) and other free software under their own licenses,
see [THIRD_PARTY.md](THIRD_PARTY.md).
