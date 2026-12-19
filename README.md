# tutti-vst3-sys

Raw, `unsafe` Rust bindings to the VST3 interfaces (SDK 3.8.0), generated from Steinberg's
`pluginterfaces` headers. The safe host binding built on them is `tutti-vst3` in
[tutti-plugin-formats](https://github.com/tutti-audio/tutti-plugin-formats).

The bindings are generated and committed: building this crate needs no SDK and no libclang, and
it has no dependencies. The generator (`generator/`, never published) reads the vendored headers
through libclang and emits, for every struct and union, size, alignment and field-offset
assertions taken from clang's own layout, so a mistranslated struct fails the build. CI
regenerates the bindings and fails on any difference.

```text
cargo run -p tutti-vst3-sys-generator -- vendor/vst3_pluginterfaces crates/tutti-vst3-sys/src/bindings.rs
```

## What is in the crate

- `Steinberg::...`: the interfaces (the type, its virtual table `...Vtbl`, its `..._iid`
  constant and a trait of its methods), structs, enums and constants, in modules that mirror the
  headers' namespaces.
- `ComPtr` and `ComRef`, smart pointers to COM objects. They are **not** `Send` or `Sync`: which
  threads may touch an interface is the interface's rule, and the safe crate decides it.
- `Class` and `ComWrapper`, to implement several interfaces on one host object. The crate docs
  state the contract the object keeps (`'static`, the reference count, `FUnknown` identity,
  release on any thread); a failed `queryInterface` writes null to `*obj`.
- `uid`, which builds a `TUID` from the four words of `DECLARE_CLASS_IID`, in Windows' GUID byte
  order on Windows and big-endian words elsewhere.

## Targets

x86_64 and aarch64 on Linux, macOS and Windows (the MSVC ABI). Any other target, 32-bit ones
included, fails with a `compile_error!`. The generator parses the headers once per target (clang's
`-target`, with no system header: `generator/stubs/` stands in for the few standard headers the
SDK includes, built from clang's per-target builtin macros) and merges the results. What the
targets disagree on is emitted under the matching `cfg`: the values of the result codes, the
underlying type of the enums (`c_int` on Windows, `c_uint` elsewhere) and, were there any, struct
layouts. Anything else that differs is an error of the generator.

C++ bit-fields (`Midi2Controller`) are one field of bytes with `const fn` getters and setters.
Records that `#pragma pack` lowers the alignment of (32-bit Windows only) are refused.

## Licence

This repository is MIT OR Apache-2.0. The generator and the COM support types started as a copy
of `com-scrape` and `com-scrape-types` from
[coupler-rs/vst3-rs](https://github.com/coupler-rs/vst3-rs) (MIT OR Apache-2.0, Micah Johnston);
see `NOTICE`. The VST3 interface headers it is generated from are MIT-licensed by Steinberg Media
Technologies GmbH (`vendor/vst3_pluginterfaces/LICENSE.txt`).
