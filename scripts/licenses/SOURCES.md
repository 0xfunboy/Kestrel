# Additional Windows license sources

The release script reads the locked Windows dependency graph and copies the license and notice files shipped in each crate. It uses local copies for missing texts so notice generation can run offline.

## Native Windows dependencies

| File | Source and use |
| --- | --- |
| `Apache-2.0.txt` | [egui workspace license](https://github.com/emilk/egui/blob/44cdd653e2317d300fb8a6c9c36b03f23991e803/LICENSE-APACHE). Shared by the AccessKit and egui crates, `gl_generator`, `khronos_api` and `profiling` when the published package omits this text. The script selects Apache-2.0 where the crate permits a choice. |
| `clipboard-win.txt` | [Boost Software License 1.0 from clipboard-win 5.5.0](https://github.com/DoumanAsh/clipboard-win/blob/a71229f8eab05000491982a0e6b4b3e66b3e0c6c/LICENSE) |
| `AccessKit-Chromium.txt` | Chromium-derived accessibility code in [accesskit 0.21.1](https://github.com/AccessKit/accesskit/blob/0b6901a8c8e6fb1cb5a2dc7c19dc7bee1cc5ad09/LICENSE.chromium), [accesskit_consumer 0.31.0 and accesskit_windows 0.29.2](https://github.com/AccessKit/accesskit/blob/5801c4a49ff9b2c9ec3f77b3c31272d0da4c5cd3/LICENSE.chromium). Both revisions contain the same text. |
| `ANGLE.txt` | [ANGLE project license](https://github.com/google/angle/blob/main/LICENSE) for the ANGLE extension XML files included in `khronos_api` 3.1.0. |

The [epaint_default_fonts 0.33.3 package](https://crates.io/api/v1/crates/epaint_default_fonts/0.33.3/download) ships its font notices in the `fonts` subdirectory. The script includes `UFL.txt` for Ubuntu Light, `OFL.txt` for Noto Emoji, `Hack-Regular.txt` for Hack and `emoji-icon-font-mit-license.txt` for Emoji Icon Font. It includes the copyright lines from TrueType name ID 0 for Ubuntu Light and Noto Emoji. Recheck those lines when updating the fonts.

## Existing license copies

The following table also records sources used by earlier WebView2 builds. Only dependencies in the current Windows graph appear in the generated notices.

| Crate and version | Local file | Original license text |
| --- | --- | --- |
| [alloc-stdlib 0.3.0](https://github.com/dropbox/rust-alloc-no-stdlib/blob/0a81fd6928ea3b33c8cd484aa4575d50ffb98012/alloc-stdlib/Cargo.toml) | `alloc-stdlib.txt` | [BSD-3-Clause](https://github.com/dropbox/rust-alloc-no-stdlib/blob/0a81fd6928ea3b33c8cd484aa4575d50ffb98012/LICENSE) |
| [dasp_sample 0.11.0](https://github.com/RustAudio/dasp/blob/97c3bb9b2363c0b46ac1633858bf1054fd02a980/dasp_sample/Cargo.toml) | `dasp_sample.txt` | [MIT](https://github.com/RustAudio/dasp/blob/97c3bb9b2363c0b46ac1633858bf1054fd02a980/LICENSE-MIT), selected from `MIT OR Apache-2.0` |
| [selectors 0.41.0](https://github.com/servo/stylo/blob/34d25f741765a0bdb894f8271852e633299352d8/selectors/Cargo.toml) | `selectors.txt` | [MPL-2.0](https://www.mozilla.org/MPL/2.0/index.txt) |
| [webview2-com 0.39.1](https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/crates/webview2-com/Cargo.toml) | `webview2-com.txt` | [MIT](https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/LICENSE) |
| [webview2-com-sys 0.39.1](https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/crates/bindings/Cargo.toml) | `webview2-com.txt` | [MIT](https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/LICENSE) |
| [webview2-com-macros 0.8.1](https://github.com/wravery/webview2-rs/blob/dffa41a8a46d3f5565eefbff2de57d38d399f158/crates/callback-macros/Cargo.toml) | `webview2-com.txt` | [MIT](https://github.com/wravery/webview2-rs/blob/dffa41a8a46d3f5565eefbff2de57d38d399f158/LICENSE) |

Both WebView2 revisions contain the same license file with Git object ID `de9a7e660e173136b351982a34f715af424ff812`.

The [notice in lib.rs](https://github.com/servo/stylo/blob/34d25f741765a0bdb894f8271852e633299352d8/selectors/lib.rs#L1-L3) points to Mozilla for the full license text. The [source code for selectors 0.41.0](https://crates.io/api/v1/crates/selectors/0.41.0/download) is available from crates.io.
