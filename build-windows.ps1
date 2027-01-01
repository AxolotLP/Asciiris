# Builds the installer for Windows (x86_64). Needs Rust, Python and Inno Setup 6.
# Usage: ./build-windows.ps1
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location $PSScriptRoot
$T = 'x86_64-pc-windows-msvc'; $D = 'build/windows'; $A = "$D/app"
$Version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(.+)"').Groups[1].Value
if (Test-Path $A) { Remove-Item -Recurse $A }
New-Item -ItemType Directory -Force "$A/licenses" | Out-Null
# No separate runtime needed, and jumps to unexpected addresses are blocked
$env:RUSTFLAGS = '-C target-feature=+crt-static -C control-flow-guard'
cargo build --release --locked --target $T
$Target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
Copy-Item "$Target/$T/release/asciiris.exe" $A
# FFmpeg, with checksum
$Wheel = "$D/ffmpeg.zip"
if (-not (Test-Path $Wheel)) {
    Invoke-WebRequest -OutFile $Wheel https://files.pythonhosted.org/packages/d9/07/73b19acba7237928a8199c5526d9370b842bf51db457c4cbe835d7d2b9cd/imageio_ffmpeg-0.8.2-py3-none-win_amd64.whl
}
if ((Get-FileHash $Wheel).Hash -ne 'C5D528E1DAA9C17C71D7A600C31E1A0983CA739A20DD014159B2B7431B0B1EA7') {
    throw 'FFmpeg: wrong checksum'
}
Expand-Archive -Force $Wheel "$D/ffmpeg"
Copy-Item "$D/ffmpeg/imageio_ffmpeg/binaries/ffmpeg-win-x86_64-v9.0.2.exe" "$A/ffmpeg.exe"
Copy-Item -Recurse LICENSE, THIRD_PARTY.md, licenses/*, assets/LiberationMono-LICENSE.txt "$A/licenses"
python packaging/licenses.py $T "$A/licenses/crates"
$Inno = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
& $Inno /Qp "/DVersion=$Version" packaging\windows.iss
