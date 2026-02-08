use std::path::Path;

use crate::{
    error::{AppError, AppResult},
    security::safe_join,
};

pub fn ensure_server_port(root_dir: &Path, server_port: u16) -> AppResult<()> {
    let path = safe_join(root_dir, Path::new("server.properties"))?;
    let content = if path.exists() {
        std::fs::read_to_string(&path).map_err(AppError::internal)?
    } else {
        String::new()
    };

    let mut found = false;
    let mut out = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim_start();
        if !trimmed.starts_with('#') && trimmed.starts_with("server-port=") {
            out.push(format!("server-port={server_port}"));
            found = true;
        } else {
            out.push(line.to_string());
        }
    }
    if !found {
        if !out.is_empty() && !out.last().map(|v| v.is_empty()).unwrap_or(false) {
            out.push(String::new());
        }
        out.push(format!("server-port={server_port}"));
    }

    let mut rendered = out.join("\n");
    if !rendered.ends_with('\n') {
        rendered.push('\n');
    }

    std::fs::write(path, rendered).map_err(AppError::internal)
}
