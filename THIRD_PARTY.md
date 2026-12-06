# Third party code

TrueLossless itself is MIT. It is built on these libraries from [crates.io](https://crates.io), all used unmodified. Exact versions are in `Cargo.lock`, and each library's full licence text comes with its source.
## Worth calling out

- **[Symphonia](https://github.com/pdeljanov/Symphonia)** (audio decoding) is **MPL-2.0**. Its source is available at that link and on crates.io. If you modify Symphonia's own files, those changes must stay MPL-2.0.
- **Fonts** built into the interface come from `epaint_default_fonts`: **OFL-1.1** and **Ubuntu Font Licence 1.0** (plus MIT/Apache-2.0 for the wrapper code).
- **AccessKit** (screen reader support) includes code derived from Chromium, under Chromium's **BSD-3-Clause** style licence.
- **MP3 filterbank values** used by the block pattern test are those defined in the ISO/IEC 11172-3 standard.

## By licence

Where a library offers a choice, either may be used (for `self_cell` we take Apache-2.0).

**MPL-2.0**: symphonia, symphonia-bundle-flac, symphonia-codec-adpcm, symphonia-codec-alac, symphonia-codec-pcm, symphonia-common, symphonia-core, symphonia-format-caf, symphonia-format-isomp4, symphonia-format-riff, symphonia-metadata

**MIT or Apache-2.0** (some also Zlib or 0BSD): accesskit, accesskit_consumer, accesskit_windows, adler2, ahash, allocator-api2, arboard, arrayvec, ash, bit-set, bit-vec, bitflags, bytemuck, bytemuck_derive, cfg-if, color, crc32fast, crossbeam-deque, crossbeam-epoch, crossbeam-utils, cursor-icon, document-features, ecolor, eframe, egui, egui_extras, egui_system_font_provider, egui-wgpu, egui-winit, either, emath, enum-map, enum-map-derive, epaint, epaint_default_fonts (code only, fonts above), equivalent, euclid, fdeflate, fearless_simd, fearless_simd_macros, flate2, font-types, fontique, glifo, glow, gpu-allocator, guillotiere, half, hashbrown, image, indexmap, itertools, khronos-egl, kurbo, lazy_static, libc, linebender_resource_handle, litrs, lock_api, log, memmap2, miniz_oxide, naga, naga-types, nohash-hasher, num-complex, num-integer, num-traits, once_cell, parking_lot, parking_lot_core, parlance, peniko, pin-project-lite, png, poll-promise, pollster, polycool, presser, primal-check, proc-macro2, profiling, quote, range-alloc, raw-window-handle, rayon, rayon-core, read-fonts, regex-lite, renderdoc-sys, rustc-hash, rustfft, scopeguard, skrifa, smallvec, smol_str, stable_deref_trait, static_assertions, strength_reduce, syn, sys-locale, thiserror, thiserror-impl, transpose, type-map, unicode-script, unicode-segmentation, unicode-width, uuid, vello_common, vello_cpu, web-time, wgpu, wgpu-core, wgpu-core-deps-windows-linux-android, wgpu-hal, wgpu-naga-bridge, wgpu-types, windows, windows_x86_64_msvc, windows-collections, windows-core, windows-future, windows-implement, windows-interface, windows-link, windows-numerics, windows-result, windows-strings, windows-sys, windows-targets, windows-threading

**MIT**: extended, harfrust, libm, ordered-float, realfft, rfd, simd-adler32, synstructure, tracing, tracing-core

**Apache-2.0**: accesskit_winit, codespan-reporting, glutin_wgl_sys, self_cell, spirv, unicode-general-category, winit

**Apache-2.0 and MIT**: dpi

**BSD-3-Clause or Apache-2.0**: moxcms, pxfm

**BSD-2-Clause, Apache-2.0 or MIT**: zerocopy, zerocopy-derive

**BSL-1.0**: clipboard-win, error-code

**ISC**: libloading

**Zlib**: foldhash

**Unlicense or MIT**: byteorder-lite

**Unicode-3.0** (some alongside MIT/Apache-2.0): unicode-ident, unicode-properties, yoke, yoke-derive, zerofrom, zerofrom-derive
