//! Pluggable zero-build-dep Tier-0 LiteRT ANE adapter for Gemma 4 E2B.
//!
//! Dynamically discovers a prebuilt `libLiteRtRuntimeCApi.dylib` via `dlopen`
//! (`MEMEX_LITERT_LIB`, Application Support, or Homebrew) or an optional runner
//! binary (`MEMEX_LITERT_RUNNER`), so standard Cargo builds need zero LiteRT SDK.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const LITERT_LIB_NAME: &str = "libLiteRtRuntimeCApi.dylib";

pub const INSTALL_INSTRUCTIONS: &str = "Install prebuilt libLiteRtRuntimeCApi.dylib into \
~/Library/Application Support/Memex/lib/ (or /opt/homebrew/lib/), or set MEMEX_LITERT_LIB \
to its absolute path. Standard Memex builds do not bundle LiteRT.";

pub const RUNTIME_UNWIRED_ERROR: &str = "LiteRT ANE runtime artifact detected on disk, but native C-API streaming bindings are not enabled in this build.";

/// Discovery result for the optional LiteRT ANE runtime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LiteRtProbe {
    LibraryFound(PathBuf),
    RunnerFound(PathBuf),
    Unavailable { searched: Vec<PathBuf> },
}

impl LiteRtProbe {
    /// Whether a LiteRT runtime file or runner binary was discovered on disk.
    pub fn detected(&self) -> bool {
        matches!(self, Self::LibraryFound(_) | Self::RunnerFound(_))
    }

    /// LiteRT ANE streaming invocation is not yet wired to native C-API bindings;
    /// honestly report `false` so callers never advertise an uncallable backend.
    pub fn available(&self) -> bool {
        false
    }

    pub fn to_status_json(&self) -> Value {
        match self {
            Self::LibraryFound(path) => json!({
                "available": false,
                "detected": true,
                "mode": "dylib_unwired",
                "path": path.to_string_lossy(),
                "accelerator": "ANE",
                "error": RUNTIME_UNWIRED_ERROR,
            }),
            Self::RunnerFound(path) => json!({
                "available": false,
                "detected": true,
                "mode": "runner_unwired",
                "path": path.to_string_lossy(),
                "accelerator": "ANE",
                "error": RUNTIME_UNWIRED_ERROR,
            }),
            Self::Unavailable { searched } => json!({
                "available": false,
                "detected": false,
                "mode": "missing",
                "path": Value::Null,
                "accelerator": "ANE",
                "searched": searched.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>(),
                "error": INSTALL_INSTRUCTIONS,
            }),
        }
    }
}

/// Ordered candidate locations for `libLiteRtRuntimeCApi.dylib`.
pub fn candidate_lib_paths(env_lib: Option<&str>, home: Option<&Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(raw) = env_lib.map(str::trim).filter(|s| !s.is_empty()) {
        paths.push(PathBuf::from(raw));
    }
    if let Some(home) = home {
        paths.push(
            home.join("Library/Application Support/Memex/lib")
                .join(LITERT_LIB_NAME),
        );
    }
    paths.push(PathBuf::from("/opt/homebrew/lib").join(LITERT_LIB_NAME));
    paths.push(PathBuf::from("/usr/local/lib").join(LITERT_LIB_NAME));
    paths
}

/// Probe candidate library and optional runner paths without failing build/startup.
pub fn probe_paths(
    env_lib: Option<&str>,
    env_runner: Option<&str>,
    home: Option<&Path>,
) -> LiteRtProbe {
    let candidates = candidate_lib_paths(env_lib, home);
    for path in &candidates {
        if path.is_file() {
            return LiteRtProbe::LibraryFound(path.clone());
        }
    }
    if let Some(runner) = env_runner
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return LiteRtProbe::RunnerFound(runner);
    }
    LiteRtProbe::Unavailable {
        searched: candidates,
    }
}

pub fn probe() -> LiteRtProbe {
    let env_lib = std::env::var("MEMEX_LITERT_LIB").ok();
    let env_runner = std::env::var("MEMEX_LITERT_RUNNER").ok();
    let home = std::env::home_dir();
    probe_paths(env_lib.as_deref(), env_runner.as_deref(), home.as_deref())
}

/// Verify that a discovered dylib can be dynamically loaded with `dlopen`.
/// Returns `Ok(())` when the OS loader opens it, or a descriptive error.
#[cfg(target_os = "macos")]
pub fn try_dlopen(path: &Path) -> Result<(), String> {
    use std::ffi::{CStr, CString};
    let c_path = CString::new(path.to_string_lossy().as_bytes())
        .map_err(|_| format!("invalid LiteRT path: {}", path.display()))?;
    unsafe {
        let handle = libc::dlopen(c_path.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if handle.is_null() {
            let err = libc::dlerror();
            let detail = if err.is_null() {
                "unknown dlopen error".to_string()
            } else {
                CStr::from_ptr(err).to_string_lossy().into_owned()
            };
            return Err(format!("failed to load {}: {detail}", path.display()));
        }
        libc::dlclose(handle);
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn try_dlopen(path: &Path) -> Result<(), String> {
    Err(format!(
        "LiteRT ANE runtime is macOS-only (cannot load {})",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_override_comes_first_in_candidate_list() {
        let home = PathBuf::from("/Users/example");
        let list = candidate_lib_paths(Some("/custom/libLiteRtRuntimeCApi.dylib"), Some(&home));
        assert_eq!(list[0], PathBuf::from("/custom/libLiteRtRuntimeCApi.dylib"));
        assert!(list[1]
            .to_string_lossy()
            .contains("Application Support/Memex/lib"));
        assert!(list.iter().any(|p| p.starts_with("/opt/homebrew/lib")));
    }

    #[test]
    fn missing_runtime_returns_graceful_instructions() {
        let temp = std::env::temp_dir().join(format!(
            "memex-litert-missing-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let probed = probe_paths(None, None, Some(&temp));
        assert!(!probed.available());
        let json = probed.to_status_json();
        assert_eq!(json["available"], false);
        assert!(json["error"]
            .as_str()
            .unwrap_or_default()
            .contains("MEMEX_LITERT_LIB"));
    }

    #[test]
    fn probe_detects_library_file_when_present() {
        let temp = std::env::temp_dir().join(format!(
            "memex-litert-found-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let lib_dir = temp.join("Library/Application Support/Memex/lib");
        std::fs::create_dir_all(&lib_dir).unwrap();
        let lib_file = lib_dir.join(LITERT_LIB_NAME);
        std::fs::write(&lib_file, b"stub").unwrap();
        let probed = probe_paths(None, None, Some(&temp));
        assert_eq!(probed, LiteRtProbe::LibraryFound(lib_file));
        assert!(probed.detected());
        assert!(!probed.available());
        let status = probed.to_status_json();
        assert_eq!(status["available"], false);
        assert_eq!(status["detected"], true);
        let _ = std::fs::remove_dir_all(&temp);
    }
}
