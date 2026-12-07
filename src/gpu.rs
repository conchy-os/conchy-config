//! Software Vulkan (`lavapipe`) detection and GPU error reporting helpers.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Stdio;
use std::sync::OnceLock;

static SOFTWARE_VULKAN: OnceLock<bool> = OnceLock::new();

/// Returns `true` when Vulkan is expected to fall back to CPU rendering (`lavapipe`).
pub fn is_software_vulkan_expected() -> bool {
    *SOFTWARE_VULKAN.get_or_init(|| {
        detect_software_vulkan_from(
            std::env::var_os("CONCHY_SOFTWARE_RENDER").as_deref(),
            std::env::var_os("LIBGL_ALWAYS_SOFTWARE").as_deref(),
            std::env::var("VK_DRIVER_FILES")
                .ok()
                .or_else(|| std::env::var("VK_ICD_FILENAMES").ok())
                .as_deref(),
            Path::new("/dev/dri"),
            Path::new("/usr/share/vulkan/icd.d"),
        )
    })
}

fn truthy_env(val: Option<&OsStr>) -> bool {
    val.and_then(|v| v.to_str())
        .is_some_and(|s| matches!(s.trim(), "1" | "true" | "yes" | "on"))
}

/// Evaluates whether software Vulkan (`lavapipe`) applies given env overrides and paths.
pub fn detect_software_vulkan_from(
    conchy_soft: Option<&OsStr>,
    libgl_soft: Option<&OsStr>,
    icd_override: Option<&str>,
    dri_dir: &Path,
    icd_dir: &Path,
) -> bool {
    if truthy_env(conchy_soft) || truthy_env(libgl_soft) {
        return true;
    }

    if let Some(paths) = icd_override {
        if !paths.trim().is_empty() {
            let entries: Vec<&str> = paths
                .split(':')
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .collect();
            if !entries.is_empty() {
                return entries.iter().all(|p| p.contains("lvp_icd"));
            }
        }
    }

    let has_render_node = std::fs::read_dir(dri_dir).ok().is_some_and(|entries| {
        entries.flatten().any(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("renderD"))
        })
    });
    if has_render_node {
        return false;
    }

    std::fs::read_dir(icd_dir).ok().is_some_and(|entries| {
        entries.flatten().any(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.starts_with("lvp_icd"))
        })
    })
}

/// Formats an actionable GPU startup failure message and shows a `conchy-lock --error-dialog`
/// window when running under a Wayland compositor.
pub fn notify_gpu_init_failure(
    app_name: &str,
    context: &str,
    err: &dyn std::fmt::Display,
) -> String {
    let msg = format!(
        "{app_name} failed to open a GPU window ({context}): {err}. \
         Install mesa-vulkan-lavapipe for software rendering or check GPU drivers."
    );
    eprintln!("{app_name}: {msg}");

    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        let title = format!("{app_name} — Graphics Error");
        let _ = std::process::Command::new("conchy-lock")
            .args([
                "--error-dialog",
                "--error-title",
                &title,
                "--error-message",
                &msg,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    msg
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn detects_lavapipe_env_and_missing_render_nodes() {
        let dir = TempDir::new().unwrap();
        let dri = dir.path().join("dri");
        let icd = dir.path().join("icd");
        std::fs::create_dir_all(&dri).unwrap();
        std::fs::create_dir_all(&icd).unwrap();

        assert!(detect_software_vulkan_from(
            Some(OsStr::new("1")),
            None,
            None,
            &dri,
            &icd
        ));
        assert!(detect_software_vulkan_from(
            None,
            Some(OsStr::new("1")),
            None,
            &dri,
            &icd
        ));
        assert!(detect_software_vulkan_from(
            None,
            None,
            Some("/usr/share/vulkan/icd.d/lvp_icd.x86_64.json"),
            &dri,
            &icd
        ));
        assert!(!detect_software_vulkan_from(
            None,
            None,
            Some("/usr/share/vulkan/icd.d/radeon_icd.json"),
            &dri,
            &icd
        ));

        std::fs::write(icd.join("lvp_icd.x86_64.json"), "{}").unwrap();
        assert!(detect_software_vulkan_from(None, None, None, &dri, &icd));

        std::fs::write(dri.join("renderD128"), "").unwrap();
        assert!(!detect_software_vulkan_from(None, None, None, &dri, &icd));
    }
}
