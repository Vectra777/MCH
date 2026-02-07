mod api;
mod app;

use wasm_bindgen::prelude::wasm_bindgen;

pub fn mount_app() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(app::App);
}

#[wasm_bindgen(start)]
pub fn start() {
    mount_app();
}
