# ZoomerRadio

A single custom GTA VI radio station based on [Yandex Music Radio](https://github.com/decadencefromheaven/gta-vi-yandex-music-radio). Original copyright and MIT license are retained in LICENSE.

## Build

On Windows with the MSVC Rust toolchain, run `cargo build --release --locked --manifest-path asi/Cargo.toml`. The output is `asi/target/release/vi_radio.dll`.

## Configuration

Place `radio.toml` beside the DLL. Copy `assets/icon.png` into an `assets` subdirectory beside the DLL, or set `cover` to your own PNG or 256×256 RGBA8 file. Replace the localhost stream placeholders with authorized HTTP(S) sources. Change the zero-based `selected` index to switch streams. Name and cover are read at startup.

The audio source supports direct streams, M3U and unencrypted HLS with MPEG-TS/AAC or fragmented MP4. Byte ranges and encrypted HLS are unsupported. This build registers one station. Game playback requires a compatible runtime and has not been verified by the local tests.

## Tests

Run `cargo test --release --locked --manifest-path asi/Cargo.toml hls::tests` for local playlist and decoder tests. Additional tests cover PCM reset and configuration parsing.
