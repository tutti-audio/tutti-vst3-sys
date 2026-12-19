//! Generates `tutti-vst3-sys`'s bindings from the VST 3 `pluginterfaces` headers.
//!
//! ```text
//! cargo run -p tutti-vst3-sys-generator -- <headers dir> <out file>
//! ```
//!
//! `<headers dir>` is the `vst3_pluginterfaces` checkout (the directory holding `base/`, `gui/`
//! and `vst/`). The headers are parsed with libclang once for each target in [`targets`], without
//! any system header: `stubs/` holds stand-ins for the few standard headers they include.

mod clang;
mod model;
mod parse;
mod print;
mod targets;

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use targets::TARGETS;

/// The SDK version the bindings are generated for.
const SDK_VERSION: &str = "3.8.0";
/// The tag of the `vst3_pluginterfaces` repository that is the SDK version.
const SDK_TAG: &str = "v3.8.0_build_66";

/// Headers that are not interfaces: they use the C++ library, or are pragmas that only make
/// sense inside the header that includes them.
const SKIP_HEADERS: [(&str, &str); 7] = [
    (
        "base/funknownimpl.h",
        "C++ smart-pointer templates over FUnknown: not an ABI",
    ),
    (
        "base/ustring.h",
        "C++ string helper classes with inline code: not an ABI",
    ),
    (
        "test/itest.h",
        "interfaces of the SDK's own test framework: not applicable to a host or plugin",
    ),
    (
        "vst/ivsttestplugprovider.h",
        "the SDK's test-plugin provider: not applicable to a host or plugin",
    ),
    (
        "base/falignpush.h",
        "pack pragmas, applied only on 32-bit Windows, which is not a target",
    ),
    (
        "base/falignpop.h",
        "pack pragmas, applied only on 32-bit Windows, which is not a target",
    ),
    (
        "vst/vstpshpack4.h",
        "pack pragmas, applied only on 32-bit Windows, which is not a target",
    ),
];

/// The libclang major version the bindings are generated with: another major may order or spell
/// things differently, so it is refused.
const LIBCLANG_MAJOR: u32 = 22;

/// The major version in a `clang version 22.1.8 (...)` string.
fn libclang_major(version: &str) -> Option<u32> {
    let rest = version.split("version ").nth(1)?;
    rest.split('.').next()?.trim().parse().ok()
}

fn find_headers(dir: &Path, relative: &Path, headers: &mut Vec<String>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let relative = relative.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            find_headers(&path, &relative, headers)?;
        } else if path.extension().is_some_and(|ext| ext == "h") {
            headers.push(
                relative
                    .to_str()
                    .ok_or(std::io::ErrorKind::InvalidData)?
                    .to_string(),
            );
        }
    }
    Ok(())
}

/// A directory that holds `pluginterfaces`, a link to the headers, as the headers include each
/// other by `pluginterfaces/...`. Removed on drop.
struct IncludeRoot(PathBuf);

impl IncludeRoot {
    fn new(headers: &Path) -> Result<IncludeRoot, Box<dyn Error>> {
        // `create_dir` fails when the name exists, so a directory another process (or an attacker)
        // made is never reused: try fresh names.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let mut attempt = 0u32;
        let root = loop {
            let candidate = std::env::temp_dir().join(format!(
                "tutti-vst3-sys-generator-{}-{nanos}-{attempt}",
                std::process::id()
            ));
            match fs::create_dir(&candidate) {
                Ok(()) => break candidate,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempt < 100 => {
                    attempt += 1;
                }
                Err(e) => return Err(e.into()),
            }
        };
        let root = IncludeRoot(root);
        root.link(headers)?;
        Ok(root)
    }

    #[cfg(unix)]
    fn link(&self, headers: &Path) -> Result<(), Box<dyn Error>> {
        std::os::unix::fs::symlink(headers.canonicalize()?, self.0.join("pluginterfaces"))?;
        Ok(())
    }

    #[cfg(not(unix))]
    fn link(&self, headers: &Path) -> Result<(), Box<dyn Error>> {
        Err(format!("the generator runs on Unix only (it links {headers:?})").into())
    }
}

impl Drop for IncludeRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn generate(headers: &Path) -> Result<String, Box<dyn Error>> {
    // The bit-field offsets and sizes are read from a little-endian libclang's view of the
    // headers; every supported target is little-endian, and the generator checks its own host
    // layout assumptions the same way.
    if !cfg!(target_endian = "little") {
        return Err("the generator runs on a little-endian host only".into());
    }
    let types = fs::read_to_string(headers.join("vst/vsttypes.h"))?;
    let version_string = format!("\"VST {SDK_VERSION}\"");
    if !types.contains(&version_string) {
        return Err(format!(
            "{} is not the SDK {SDK_VERSION} ({SDK_TAG}): vst/vsttypes.h has no {version_string}",
            headers.display()
        )
        .into());
    }

    let mut names = Vec::new();
    find_headers(headers, Path::new(""), &mut names)?;
    names.retain(|name| !SKIP_HEADERS.iter().any(|(skipped, _)| skipped == name));
    names.sort();
    let mut source = String::new();
    for name in &names {
        writeln!(source, "#include \"pluginterfaces/{name}\"")?;
    }

    let root = IncludeRoot::new(headers)?;
    let stubs = Path::new(env!("CARGO_MANIFEST_DIR")).join("stubs");

    clang_sys::load()?;
    let version = clang::clang_version();
    if libclang_major(&version) != Some(LIBCLANG_MAJOR) {
        return Err(format!(
            "the bindings are generated with libclang {LIBCLANG_MAJOR}, found `{version}`: set \
             LIBCLANG_PATH to a libclang {LIBCLANG_MAJOR}"
        )
        .into());
    }

    let mut namespace: Option<model::Namespace> = None;
    for (id, target) in TARGETS.iter().enumerate() {
        eprintln!("parsing for {}", target.clang);
        let unit = clang::TranslationUnit::new(
            &source,
            std::slice::from_ref(&root.0),
            std::slice::from_ref(&stubs),
            target.clang,
        )
        .map_err(|e| format!("{}: {e}", target.clang))?;
        let parsed =
            parse::parse(&unit.cursor(), id).map_err(|e| format!("{}: {e}", target.clang))?;
        match &mut namespace {
            None => namespace = Some(parsed),
            Some(namespace) => namespace
                .merge(parsed)
                .map_err(|e| format!("{}: {e}", target.clang))?,
        }
    }
    let namespace = namespace.expect("there is a target");

    let mut out = Vec::new();
    writeln!(
        out,
        "// @generated by tutti-vst3-sys-generator from the VST {SDK_VERSION} pluginterfaces headers"
    )?;
    writeln!(
        out,
        "// (steinbergmedia/vst3_pluginterfaces, tag {SDK_TAG}). Do not edit: regenerate with"
    )?;
    writeln!(
        out,
        "// `cargo run -p tutti-vst3-sys-generator -- vendor/vst3_pluginterfaces crates/tutti-vst3-sys/src/bindings.rs`."
    )?;
    writeln!(out, "//")?;
    writeln!(
        out,
        "// Struct layouts are asserted against clang's for each of these targets:"
    )?;
    for target in &TARGETS {
        writeln!(out, "//   {} ({} {})", target.clang, target.arch, target.os)?;
    }
    writeln!(out, "//")?;
    writeln!(out, "// Generated with libclang {LIBCLANG_MAJOR}.")?;
    writeln!(out, "//")?;
    writeln!(
        out,
        "// Left out on purpose (each is `not applicable` or a C++ implementation detail):"
    )?;
    for (header, reason) in &SKIP_HEADERS {
        writeln!(out, "//   header {header}: {reason}")?;
    }
    for (name, reason) in &parse::SKIP_CONSTANTS {
        writeln!(out, "//   constant {name}: {reason}")?;
    }
    for name in &parse::SKIP_TYPES {
        writeln!(out, "//   type {name}: a C++ helper class, not an ABI")?;
    }
    writeln!(out)?;
    writeln!(out, "#[cfg(not({}))]", targets::cfg_supported())?;
    writeln!(
        out,
        "compile_error!(\"tutti-vst3-sys supports x86_64 and aarch64 on Linux, macOS and Windows (MSVC) only: its struct layouts are checked for those\");"
    )?;
    let mut printer = print::RustPrinter::new(&mut out);
    printer.print_namespace(&namespace)?;

    Ok(String::from_utf8(out)?)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [headers, out] = args.as_slice() else {
        eprintln!("usage: tutti-vst3-sys-generator <headers dir> <out file>");
        return ExitCode::from(2);
    };

    match generate(Path::new(headers)) {
        Ok(bindings) => {
            let written = fs::File::create(out).and_then(|mut f| f.write_all(bindings.as_bytes()));
            if let Err(e) = written {
                eprintln!("error: writing {out}: {e}");
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_major_version_is_read_from_libclangs_string() {
        assert_eq!(
            libclang_major("clang version 22.1.8 (Fedora 22.1.8-1)"),
            Some(22)
        );
        assert_eq!(libclang_major("Ubuntu clang version 18.1.3"), Some(18));
        assert_eq!(libclang_major("something else"), None);
    }
}
