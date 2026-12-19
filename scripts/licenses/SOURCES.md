# Additional Windows license sources

The following packages in `Cargo.lock` omit the license text from their published crate directories. For each version, the `Cargo.toml.orig` file distributed by crates.io was compared with the manifest at the revision listed in `.cargo_vcs_info.json`. The first column links to those revisions.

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
