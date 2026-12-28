//! Which host produced a soak report.
//!
//! The cut-over needs runs from representative macOS and Linux hosts, so a
//! report that does not say where it came from is not evidence. The facts are
//! taken from the build target and the running process — nothing is asked of
//! the operator, who would have to be trusted to answer accurately.

use serde::{Deserialize, Serialize};

/// The host a soak run was captured on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostFacts {
    /// The operating system — `linux`, `macos`, and so on.
    pub os: String,
    /// The processor architecture — `aarch64`, `x86_64`.
    pub arch: String,
    /// The operating system family — `unix` or `windows`.
    pub family: String,
    /// Logical processors visible to this process, when they can be read.
    pub cpu_count: Option<usize>,
}

impl HostFacts {
    /// The host this process is running on.
    #[must_use]
    pub fn detect() -> Self {
        Self {
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            family: std::env::consts::FAMILY.to_string(),
            cpu_count: std::thread::available_parallelism()
                .ok()
                .map(std::num::NonZeroUsize::get),
        }
    }

    /// Whether a timing taken on `other` is comparable with one taken here:
    /// the operating system and architecture are the same.
    #[must_use]
    pub(crate) fn same_platform(&self, other: &Self) -> bool {
        self.os == other.os && self.arch == other.arch
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_the_host_it_runs_on() {
        let host = HostFacts::detect();

        assert!(!host.os.is_empty());
        assert!(!host.arch.is_empty());
        assert_eq!(host.family, std::env::consts::FAMILY);
    }

    #[test]
    fn a_platform_is_the_operating_system_and_the_architecture() {
        let host = |os: &str, arch: &str, cpu_count| HostFacts {
            os: os.to_string(),
            arch: arch.to_string(),
            family: "unix".to_string(),
            cpu_count,
        };
        let here = host("linux", "aarch64", Some(4));

        assert!(here.same_platform(&host("linux", "aarch64", None)));
        assert!(!here.same_platform(&host("macos", "aarch64", Some(4))));
        assert!(!here.same_platform(&host("linux", "x86_64", Some(4))));
    }
}
