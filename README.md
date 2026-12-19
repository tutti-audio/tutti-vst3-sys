# tutti-vst3-sys

Raw, `unsafe` Rust bindings to the VST3 interfaces (SDK 3.8.0), generated from Steinberg's
`pluginterfaces` headers. The safe host binding built on them is `tutti-vst3` in
[tutti-plugin-formats](https://github.com/tutti-audio/tutti-plugin-formats).

The bindings are generated and committed: building this crate needs no SDK and no libclang.
The generator (`generator/`, never published) reads the vendored headers through libclang and
emits, for every struct, size, alignment and field-offset assertions taken from clang's own
layout, so a mistranslated struct fails the build. CI regenerates the bindings and fails on
any difference.

The generator started as a copy of `com-scrape` from
[coupler-rs/vst3-rs](https://github.com/coupler-rs/vst3-rs) (MIT OR Apache-2.0, Micah Johnston).

## Licence

This repository is MIT OR Apache-2.0. The VST3 interface headers it is generated from are
MIT-licensed by Steinberg Media Technologies GmbH (`vendor/vst3_pluginterfaces/LICENSE.txt`).
