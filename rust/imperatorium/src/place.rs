//! Putting the binary where it runs from: install and update both place it
//! this way.

use std::path::{Path, PathBuf};

/// Copy beside, then rename into place: a running copy (a hook holds it)
/// is renamed out of the way first, which Windows allows.
pub fn place_binary(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(dir) = dst.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = dst.with_extension("new");
    std::fs::copy(src, &tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    let mut moved: Option<PathBuf> = None;
    if dst.exists() {
        let old = dst.with_extension(format!("old-{}", crate::claude_settings::stamp()));
        std::fs::rename(dst, &old).map_err(|e| format!("{}: {e}", dst.display()))?;
        moved = Some(old);
    }
    if let Err(e) = std::fs::rename(&tmp, dst) {
        // Put the old one back: no binary at all is worse than the old one.
        if let Some(old) = moved {
            let _ = std::fs::rename(&old, dst);
        }
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", dst.display()));
    }
    Ok(())
}
