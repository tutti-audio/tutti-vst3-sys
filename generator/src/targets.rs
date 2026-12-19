//! The targets the bindings are generated for.

use crate::model::TargetId;

/// One target the headers are parsed for.
#[derive(Debug)]
pub struct Target {
    /// clang's triple for the target.
    pub clang: &'static str,
    /// `cfg(target_arch)`.
    pub arch: &'static str,
    /// `cfg(target_os)`.
    pub os: &'static str,
}

/// The supported targets: 64-bit x86 and ARM on Linux, macOS and Windows. Windows is the MSVC ABI.
pub const TARGETS: [Target; 6] = [
    Target {
        clang: "x86_64-unknown-linux-gnu",
        arch: "x86_64",
        os: "linux",
    },
    Target {
        clang: "aarch64-unknown-linux-gnu",
        arch: "aarch64",
        os: "linux",
    },
    Target {
        clang: "x86_64-apple-darwin",
        arch: "x86_64",
        os: "macos",
    },
    Target {
        clang: "arm64-apple-darwin",
        arch: "aarch64",
        os: "macos",
    },
    Target {
        clang: "x86_64-pc-windows-msvc",
        arch: "x86_64",
        os: "windows",
    },
    Target {
        clang: "aarch64-pc-windows-msvc",
        arch: "aarch64",
        os: "windows",
    },
];

fn all_of(targets: &[TargetId]) -> String {
    let mut conditions: Vec<String> = Vec::new();
    for &id in targets {
        let t = &TARGETS[id];
        conditions.push(format!(
            "all(target_arch = \"{}\", target_os = \"{}\")",
            t.arch, t.os
        ));
    }
    if conditions.len() == 1 {
        conditions.pop().unwrap()
    } else {
        format!("any({})", conditions.join(", "))
    }
}

/// The `cfg` predicate selecting exactly `targets`, or `None` when they are every target.
pub fn cfg_for(targets: &[TargetId]) -> Option<String> {
    let mut targets = targets.to_vec();
    targets.sort_unstable();
    targets.dedup();
    if targets.len() == TARGETS.len() {
        return None;
    }

    let select = |f: &dyn Fn(&Target) -> bool| -> Vec<TargetId> {
        (0..TARGETS.len()).filter(|&i| f(&TARGETS[i])).collect()
    };

    let mut oses: Vec<&str> = TARGETS.iter().map(|t| t.os).collect();
    oses.dedup();
    let mut arches: Vec<&str> = TARGETS.iter().map(|t| t.arch).collect();
    arches.sort_unstable();
    arches.dedup();

    for os in &oses {
        if select(&|t| t.os == *os) == targets {
            return Some(format!("target_os = \"{os}\""));
        }
        if select(&|t| t.os != *os) == targets {
            return Some(format!("not(target_os = \"{os}\")"));
        }
    }
    for arch in &arches {
        if select(&|t| t.arch == *arch) == targets {
            return Some(format!("target_arch = \"{arch}\""));
        }
    }
    Some(all_of(&targets))
}

/// The `cfg` predicate true on exactly the supported targets.
pub fn cfg_supported() -> String {
    // Windows is MSVC only: the layouts and the vtable order of the headers are the MSVC ABI's
    // (windows-gnu is refused, not guessed).
    let all = all_of(&(0..TARGETS.len()).collect::<Vec<_>>());
    format!("all({all}, any(not(target_os = \"windows\"), target_env = \"msvc\"))")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_target_needs_no_cfg() {
        assert_eq!(cfg_for(&[0, 1, 2, 3, 4, 5]), None);
    }

    #[test]
    fn an_os_is_named_by_its_os() {
        assert_eq!(cfg_for(&[4, 5]).unwrap(), "target_os = \"windows\"");
        assert_eq!(cfg_for(&[0, 1]).unwrap(), "target_os = \"linux\"");
    }

    #[test]
    fn all_but_an_os_is_its_negation() {
        assert_eq!(
            cfg_for(&[0, 1, 2, 3]).unwrap(),
            "not(target_os = \"windows\")"
        );
    }

    #[test]
    fn an_arch_is_named_by_its_arch() {
        assert_eq!(cfg_for(&[1, 3, 5]).unwrap(), "target_arch = \"aarch64\"");
    }

    #[test]
    fn a_single_target_is_an_arch_and_an_os() {
        assert_eq!(
            cfg_for(&[3]).unwrap(),
            "all(target_arch = \"aarch64\", target_os = \"macos\")"
        );
    }

    #[test]
    fn an_irregular_set_lists_its_targets() {
        assert_eq!(
            cfg_for(&[0, 3]).unwrap(),
            "any(all(target_arch = \"x86_64\", target_os = \"linux\"), all(target_arch = \"aarch64\", target_os = \"macos\"))"
        );
    }

    #[test]
    fn the_supported_gate_refuses_windows_without_msvc() {
        assert!(cfg_supported().contains("target_env = \"msvc\""));
    }
}
