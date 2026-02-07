use std::path::{Component, Path, PathBuf};

use crate::error::AppError;

pub fn safe_server_slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if ch == ' ' || ch == '-' || ch == '_' {
            out.push('-');
        }
    }
    while out.contains("--") {
        out = out.replace("--", "-");
    }
    out.trim_matches('-').to_string()
}

pub fn safe_join(base: &Path, candidate: &Path) -> Result<PathBuf, AppError> {
    let mut out = PathBuf::from(base);
    for component in candidate.components() {
        match component {
            Component::Normal(p) => out.push(p),
            Component::CurDir => {}
            _ => return Err(AppError::BadRequest("Invalid path segment".to_string())),
        }
    }
    Ok(out)
}

pub fn ensure_within(base: &Path, target: &Path) -> Result<(), AppError> {
    let base = base
        .canonicalize()
        .map_err(|e| AppError::internal(format!("canonicalize base: {e}")))?;
    let target = target
        .canonicalize()
        .map_err(|e| AppError::internal(format!("canonicalize target: {e}")))?;
    if target.starts_with(&base) {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}
