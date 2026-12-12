//! Small filesystem helpers shared by the local persistence layers.

use std::fs;
use std::path::Path;

use uuid::Uuid;

use crate::CoreError;

/// Replaces `path` with `bytes` through a temporary sibling file.
///
/// # Errors
///
/// Returns [`CoreError::Storage`] when the temporary file or the rename fails.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), CoreError> {
    let file_name = path
        .file_name()
        .ok_or_else(|| CoreError::Storage("path has no file name".to_owned()))?;
    let tmp = path.with_file_name(format!(
        ".{}.{}.tmp",
        file_name.to_string_lossy(),
        Uuid::new_v4()
    ));
    fs::write(&tmp, bytes).map_err(|err| CoreError::Storage(err.to_string()))?;
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(CoreError::Storage(err.to_string()));
    }
    Ok(())
}
