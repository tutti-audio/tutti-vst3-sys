//! Compiles `cxx/harness.cpp` against Steinberg's headers with the platform's C++ compiler.
//!
//! The headers include each other as `pluginterfaces/...`, so they are copied into
//! `OUT_DIR/pluginterfaces` (a copy works on every OS; a link needs privileges on Windows).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let headers = manifest.join("../vendor/vst3_pluginterfaces");
    assert!(
        headers.join("base/funknown.h").exists(),
        "{} is empty: run `git submodule update --init`",
        headers.display()
    );
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let include = out.join("include");
    copy_dir(&headers, &include.join("pluginterfaces")).unwrap();

    cc::Build::new()
        .cpp(true)
        .std("c++14")
        .include(&include)
        .include("cxx")
        .file("cxx/harness.cpp")
        .warnings(false)
        .compile("harness");

    println!("cargo:rerun-if-changed=cxx/harness.cpp");
    println!("cargo:rerun-if-changed=cxx/vststructsizecheck.h");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../vendor/vst3_pluginterfaces");
}
