use crate::api::CreateServerRequest;
use crate::model::{LoaderKind, ServerType};

pub fn validate_server_request(req: &CreateServerRequest) -> Result<(), String> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err("Server name is required".to_string());
    }
    if name.len() > 64 {
        return Err("Server name must be <= 64 chars".to_string());
    }
    if req.min_mem_mb < 512 {
        return Err("Minimum memory must be at least 512MB".to_string());
    }
    if req.max_mem_mb < req.min_mem_mb {
        return Err("Maximum memory must be >= minimum memory".to_string());
    }
    if req.max_mem_mb > 131_072 {
        return Err("Maximum memory is unrealistically high".to_string());
    }
    if !req.eula_accepted {
        return Err("EULA must be accepted".to_string());
    }

    match req.server_type {
        ServerType::Modded => {
            if req.loader.is_none() {
                return Err("Modded servers require a loader".to_string());
            }
            if req
                .loader_version
                .as_deref()
                .unwrap_or_default()
                .trim()
                .is_empty()
            {
                return Err("Modded servers require a loader version".to_string());
            }
        }
        _ => {
            if req.loader.is_some() || req.loader_version.is_some() {
                return Err("Loader values are only valid for modded type servers".to_string());
            }
        }
    }

    if let Some(loader) = req.loader {
        match loader {
            LoaderKind::Fabric | LoaderKind::Forge | LoaderKind::NeoForge | LoaderKind::Quilt => {}
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::CreateServerRequest;

    #[test]
    fn modded_needs_loader() {
        let req = CreateServerRequest {
            name: "x".into(),
            server_type: ServerType::Modded,
            mc_version: "1.20.1".into(),
            loader: None,
            loader_version: None,
            java_path: None,
            min_mem_mb: 1024,
            max_mem_mb: 2048,
            jvm_args: None,
            eula_accepted: true,
        };
        assert!(validate_server_request(&req).is_err());
    }

    #[test]
    fn modpack_without_loader_is_valid() {
        let req = CreateServerRequest {
            name: "pack".into(),
            server_type: ServerType::Modpack,
            mc_version: "1.21.4".into(),
            loader: None,
            loader_version: None,
            java_path: None,
            min_mem_mb: 2048,
            max_mem_mb: 4096,
            jvm_args: None,
            eula_accepted: true,
        };
        assert!(validate_server_request(&req).is_ok());
    }
}
