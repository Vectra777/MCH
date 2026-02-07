#[cfg(target_arch = "wasm32")]
fn main() {
    mch_web::mount_app();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    println!("mch-web is a WebAssembly SPA. Build with trunk for browser usage.");
}
