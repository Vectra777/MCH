#[cfg(target_arch = "wasm32")]
mod wasm;

#[cfg(target_arch = "wasm32")]
pub use wasm::mount_app;

#[cfg(not(target_arch = "wasm32"))]
pub fn mount_app() {}
