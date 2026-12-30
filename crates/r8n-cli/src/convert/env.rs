//! Facts about the machine, spelled the same way wherever they come from.
//!
//! `os`, `arch` and `cpu` decide whether two runs are comparable, and they are
//! compared as exact strings. So each has one spelling: Rust's names for `os`
//! and `arch` (`macos`, not `Darwin`; `aarch64`, not `arm64`), and for `cpu`
//! the name the processor reports about itself. Things that can change on one
//! machine (clock speed, load, kernel version) are never part of them.

use std::collections::BTreeMap;

/// Fill in what the inputs did not record. If they did and it disagrees with
/// this machine, the benchmark ran somewhere else and detection would lie.
pub fn add_detected(
    environment: &mut BTreeMap<String, String>,
    stated: &[(String, String)],
) -> Result<(), String> {
    let cpu = detect_cpu();
    if cpu.is_none() && !stated.iter().any(|(k, _)| k == "cpu") && !environment.contains_key("cpu")
    {
        eprintln!("warning: cannot identify the CPU here; state it with --env cpu=NAME");
    }
    let facts = [
        ("os", Some(std::env::consts::OS.to_string())),
        ("arch", Some(std::env::consts::ARCH.to_string())),
        ("cpu", cpu),
    ];
    for (key, value) in facts {
        let Some(value) = value else { continue };
        let known = environment
            .entry(key.to_string())
            .or_insert_with(|| value.clone());
        if *known != value && !stated.iter().any(|(k, _)| k == key) {
            return Err(format!(
                "--detect-env: the input was measured on {key} \"{known}\", but this machine has \"{value}\"; \
                 convert where the benchmark ran, or state it with --env {key}=..."
            ));
        }
    }
    // What this process may use, which containers and affinity can limit.
    // Informational: it is not one of the keys that must match.
    if let Ok(n) = std::thread::available_parallelism() {
        environment
            .entry("cpu_count".into())
            .or_insert(n.to_string());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn detect_cpu() -> Option<String> {
    let output = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "machdep.cpu.brand_string"])
        .output()
        .ok()?;
    let name = collapse_spaces(&String::from_utf8_lossy(&output.stdout));
    (output.status.success() && !name.is_empty()).then_some(name)
}

#[cfg(target_os = "linux")]
fn detect_cpu() -> Option<String> {
    cpu_from_proc(&std::fs::read_to_string("/proc/cpuinfo").ok()?)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn detect_cpu() -> Option<String> {
    None
}

/// The distinct processors in `/proc/cpuinfo`, sorted, so neither the number
/// of cores nor the order in which they are listed matters.
///
/// x86 has a `model name`. Arm has only numbers; `lscpu` and others turn them
/// into names with tables that grow over time, which would make the same
/// machine change its name after an update, so the numbers are kept:
/// `arm 0x41/0xd0c` (implementer/part).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn cpu_from_proc(text: &str) -> Option<String> {
    let mut names = std::collections::BTreeSet::new();
    let mut implementer = "";
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match (key.trim(), value.trim()) {
            (_, "" | "unknown") => {}
            ("model name", name) if !text.contains("CPU implementer") => {
                names.insert(collapse_spaces(name));
            }
            ("CPU implementer", id) => implementer = id,
            ("CPU part", part) => {
                names.insert(format!("arm {implementer}/{part}"));
            }
            _ => {}
        }
    }
    (!names.is_empty()).then(|| names.into_iter().collect::<Vec<_>>().join(" + "))
}

/// Whether a CPU name recorded by another tool is the processor's own. On Arm
/// Linux it is not (see [`cpu_from_proc`]).
pub fn brand_names_the_cpu(os: &str, arch: &str) -> bool {
    os == "macos" || matches!(arch, "x86_64" | "x86")
}

pub fn normal_os(name: &str) -> String {
    match name.to_lowercase().as_str() {
        "darwin" => "macos".into(),
        other => other.into(),
    }
}

pub fn normal_arch(name: &str) -> String {
    match name.to_lowercase().as_str() {
        "arm64" => "aarch64".into(),
        "amd64" => "x86_64".into(),
        "i386" | "i686" => "x86".into(),
        other => other.into(),
    }
}

/// Some processors pad their name with spaces.
pub fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x86_name_ignores_cores_clock_and_padding() {
        let core = |id: u32, mhz: &str| {
            format!(
                "processor\t: {id}\nmodel\t\t: 79\nmodel name\t:       Intel(R) Xeon(R) CPU  E5-2673 v4 @ 2.30GHz\ncpu MHz\t\t: {mhz}\n\n"
            )
        };
        let expected = Some("Intel(R) Xeon(R) CPU E5-2673 v4 @ 2.30GHz".to_string());
        assert_eq!(cpu_from_proc(&core(0, "2294.7")), expected);
        assert_eq!(
            cpu_from_proc(&(core(0, "1200.0") + &core(1, "3100.2"))),
            expected
        );
    }

    #[test]
    fn arm_uses_the_ids_of_every_kind_of_core() {
        let core = |part: &str| {
            format!(
                "BogoMIPS\t: 50.00\nCPU implementer\t: 0x41\nCPU architecture: 8\nCPU part\t: {part}\n\n"
            )
        };
        assert_eq!(
            cpu_from_proc(&core("0xd0c")).as_deref(),
            Some("arm 0x41/0xd0c")
        );
        let big_little = core("0xd0b") + &core("0xd05") + &core("0xd0b");
        assert_eq!(
            cpu_from_proc(&big_little).as_deref(),
            Some("arm 0x41/0xd05 + arm 0x41/0xd0b")
        );
    }

    /// Shortened from the logs of GitHub-hosted runners (December 2026).
    #[test]
    fn names_on_github_runners() {
        let x86 = |vendor: &str, name: &str, mhz: &str| {
            let core = |id: u32| {
                format!(
                    "processor\t: {id}\nvendor_id\t: {vendor}\ncpu family\t: 25\nmodel\t\t: 1\nmodel name\t: {name}\nstepping\t: 1\nmicrocode\t: 0xffffffff\ncpu MHz\t\t: {mhz}\npower management:\n\n"
                )
            };
            core(0) + &core(1)
        };
        for (vendor, name, mhz) in [
            (
                "AuthenticAMD",
                "AMD EPYC 7763 64-Core Processor",
                "3244.473",
            ),
            (
                "AuthenticAMD",
                "AMD EPYC 9V74 80-Core Processor",
                "3702.117",
            ),
            (
                "AuthenticAMD",
                "AMD EPYC 9V45 96-Core Processor",
                "4610.709",
            ),
            (
                "GenuineIntel",
                "INTEL(R) XEON(R) PLATINUM 8573C",
                "3087.734",
            ),
            (
                "GenuineIntel",
                "Intel(R) Xeon(R) Platinum 8370C CPU @ 2.80GHz",
                "3494.158",
            ),
            ("GenuineIntel", "Intel(R) Xeon(R) 6973P-C", "3600.000"),
        ] {
            assert_eq!(
                cpu_from_proc(&x86(vendor, name, mhz)).as_deref(),
                Some(name)
            );
        }
        let arm = "processor\t: 0\nBogoMIPS\t: 2000.00\nCPU implementer\t: 0x41\nCPU architecture: 8\nCPU variant\t: 0x0\nCPU part\t: 0xd49\nCPU revision\t: 0\n";
        assert_eq!(cpu_from_proc(arm).as_deref(), Some("arm 0x41/0xd49"));
    }

    #[test]
    fn no_name_is_not_a_name() {
        assert_eq!(cpu_from_proc("processor : 0\nmodel name : unknown\n"), None);
        assert_eq!(cpu_from_proc("processor : 0\nhart : 1\n"), None);
    }

    #[test]
    fn one_spelling_per_platform() {
        assert_eq!(normal_os("Darwin"), "macos");
        assert_eq!(normal_os("Linux"), "linux");
        assert_eq!(normal_arch("arm64"), "aarch64");
        assert_eq!(normal_arch("AMD64"), "x86_64");
        assert_eq!(normal_arch("riscv64"), "riscv64");
    }
}
