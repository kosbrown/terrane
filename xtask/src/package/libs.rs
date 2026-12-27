//! The shared-library check of the packaged binaries (plan.json D1, definition of done).
//!
//! The tar.gz must run on a plain Linux desktop, so each binary may link only to:
//! the C library and its runtime (glibc and the GCC unwinder `libgcc_s`, which Rust needs for
//! panics), the X11 and Wayland client libraries, and the Vulkan loader. `ldd` lists what the
//! dynamic loader resolves at start; libraries that winit and wgpu open later with `dlopen`
//! (X11, Wayland, `libvulkan.so.1`, and `libdbus-1.so.3` for the file dialogs of the desktop) do
//! not show up there, and that is allowed.
//!
//! The highest `GLIBC_x.y` symbol version the binary needs is read with `objdump -T`: it is the
//! oldest glibc the package runs on, and the README states it.

use std::path::Path;
use std::process::Command;

/// What a needed library belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibGroup {
    /// glibc, the dynamic loader, the kernel's vDSO and `libgcc_s`.
    CRuntime,
    /// X11 or XCB client libraries and xkbcommon.
    X11,
    /// Wayland client libraries.
    Wayland,
    /// The Vulkan loader.
    Vulkan,
}

/// Library name prefixes (sonames up to the first `.so`) and their group.
const ALLOWED_PREFIXES: &[(&str, LibGroup)] = &[
    ("linux-vdso", LibGroup::CRuntime),
    ("libc", LibGroup::CRuntime),
    ("libm", LibGroup::CRuntime),
    ("libpthread", LibGroup::CRuntime),
    ("libdl", LibGroup::CRuntime),
    ("librt", LibGroup::CRuntime),
    ("libutil", LibGroup::CRuntime),
    ("libgcc_s", LibGroup::CRuntime),
    ("libX11", LibGroup::X11),
    ("libX11-xcb", LibGroup::X11),
    ("libXcursor", LibGroup::X11),
    ("libXrandr", LibGroup::X11),
    ("libXi", LibGroup::X11),
    ("libXext", LibGroup::X11),
    ("libXrender", LibGroup::X11),
    ("libXfixes", LibGroup::X11),
    ("libXau", LibGroup::X11),
    ("libXdmcp", LibGroup::X11),
    ("libxcb", LibGroup::X11),
    ("libxkbcommon", LibGroup::X11),
    ("libxkbcommon-x11", LibGroup::X11),
    ("libwayland-client", LibGroup::Wayland),
    ("libwayland-cursor", LibGroup::Wayland),
    ("libwayland-egl", LibGroup::Wayland),
    ("libvulkan", LibGroup::Vulkan),
];

/// One line of `ldd` output: the library name and whether the loader found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeededLib {
    pub name: String,
    pub found: bool,
}

/// Parses `ldd` output into the needed libraries (the first word of each line; a library
/// is missing when its line says `not found`).
pub fn parse_ldd(text: &str) -> Vec<NeededLib> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let first = line.split_whitespace().next()?;
            if first.ends_with(':') || line.starts_with("statically linked") {
                return None;
            }
            let name = Path::new(first).file_name()?.to_string_lossy().into_owned();
            Some(NeededLib {
                name,
                found: !line.contains("not found"),
            })
        })
        .collect()
}

/// The dynamic loader's name start (`ld-linux-x86-64.so.2`, `ld-linux-aarch64.so.1`).
const LOADER_PREFIX: &str = "ld-linux";

/// The group of a library, or `None` when the package must not depend on it.
pub fn group_of(lib_name: &str) -> Option<LibGroup> {
    let stem = lib_name.split(".so").next().unwrap_or(lib_name);
    if stem.starts_with(LOADER_PREFIX) {
        return Some(LibGroup::CRuntime);
    }
    ALLOWED_PREFIXES
        .iter()
        .find(|(prefix, _)| stem == *prefix)
        .map(|(_, group)| *group)
}

/// The problems of one binary's library list: missing and not allowed libraries.
pub fn problems(libs: &[NeededLib]) -> Vec<String> {
    libs.iter()
        .filter_map(|lib| {
            if !lib.found {
                Some(format!("{}: not found", lib.name))
            } else if group_of(&lib.name).is_none() {
                Some(format!(
                    "{}: not allowed (only glibc, X11/Wayland and the Vulkan loader)",
                    lib.name
                ))
            } else {
                None
            }
        })
        .collect()
}

/// The highest `GLIBC_major.minor` version named in `objdump -T` output.
pub fn max_glibc(objdump_text: &str) -> Option<(u32, u32)> {
    objdump_text
        .split(|c: char| c.is_whitespace() || c == '(' || c == ')')
        .filter_map(|word| word.strip_prefix("GLIBC_"))
        .filter_map(|version| {
            let mut parts = version.split('.');
            let major = parts.next()?.parse().ok()?;
            let minor = parts.next().and_then(|m| m.parse().ok()).unwrap_or(0);
            Some((major, minor))
        })
        .max()
}

/// The checked library list of one binary.
#[derive(Debug, Clone)]
pub struct LibReport {
    pub libs: Vec<NeededLib>,
    pub glibc: Option<(u32, u32)>,
}

/// Runs `ldd` and `objdump -T` on `binary`; an error lists every problem.
pub fn check_binary(binary: &Path) -> Result<LibReport, String> {
    let ldd_text = command_text("ldd", binary)?;
    let libs = parse_ldd(&ldd_text);
    let found = problems(&libs);
    if !found.is_empty() {
        return Err(format!("{}: {}", binary.display(), found.join("; ")));
    }
    let glibc = command_text("objdump", binary)
        .ok()
        .and_then(|t| max_glibc(&t));
    Ok(LibReport { libs, glibc })
}

/// The stdout of `ldd <binary>` or `objdump -T <binary>`.
fn command_text(program: &str, binary: &Path) -> Result<String, String> {
    let mut cmd = Command::new(program);
    if program == "objdump" {
        cmd.arg("-T");
    }
    let out = cmd
        .arg(binary)
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{program} {} failed: {}",
            binary.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LDD_RELEASE_APP: &str = "\tlinux-vdso.so.1 (0x00007fb21a008000)
\tlibgcc_s.so.1 => /lib/x86_64-linux-gnu/libgcc_s.so.1 (0x00007fb2173c5000)
\tlibm.so.6 => /lib/x86_64-linux-gnu/libm.so.6 (0x00007fb2172dc000)
\tlibc.so.6 => /lib/x86_64-linux-gnu/libc.so.6 (0x00007fb217000000)
\t/lib64/ld-linux-x86-64.so.2 (0x00007fb21a00a000)
";

    #[test]
    fn a_glibc_only_binary_has_no_problems() {
        let libs = parse_ldd(LDD_RELEASE_APP);
        let names: Vec<&str> = libs.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "linux-vdso.so.1",
                "libgcc_s.so.1",
                "libm.so.6",
                "libc.so.6",
                "ld-linux-x86-64.so.2"
            ]
        );
        assert!(problems(&libs).is_empty());
    }

    #[test]
    fn window_system_and_vulkan_libraries_are_allowed() {
        assert_eq!(group_of("libX11.so.6"), Some(LibGroup::X11));
        assert_eq!(group_of("libxkbcommon-x11.so.0"), Some(LibGroup::X11));
        assert_eq!(group_of("libwayland-client.so.0"), Some(LibGroup::Wayland));
        assert_eq!(group_of("libvulkan.so.1"), Some(LibGroup::Vulkan));
    }

    #[test]
    fn other_libraries_and_missing_ones_are_problems() {
        let text = "\tlibssl.so.3 => /lib/libssl.so.3 (0x1)\n\tlibvulkan.so.1 => not found\n";
        let found = problems(&parse_ldd(text));
        assert_eq!(found.len(), 2);
        assert!(found[0].starts_with("libssl.so.3: not allowed"));
        assert_eq!(found[1], "libvulkan.so.1: not found");
    }

    #[test]
    fn a_prefix_must_match_the_whole_stem() {
        assert_eq!(group_of("libcrypto.so.3"), None);
        assert_eq!(group_of("libmagic.so.1"), None);
    }

    #[test]
    fn the_header_line_of_several_files_is_skipped() {
        let libs = parse_ldd("/x/terrane:\n\tlibc.so.6 => /lib/libc.so.6 (0x1)\n");
        assert_eq!(libs.len(), 1);
    }

    #[test]
    fn max_glibc_reads_the_highest_symbol_version() {
        let text = "0000 DF *UND* 0000 (GLIBC_2.2.5) memcpy\n\
                    0000 DF *UND* 0000 (GLIBC_2.39) pidfd_spawnp\n\
                    0000 DF *UND* 0000 GLIBC_2.17 clock_gettime\n";
        assert_eq!(max_glibc(text), Some((2, 39)));
        assert_eq!(max_glibc("no versions"), None);
    }
}
