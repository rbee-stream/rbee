use std::path::Path;

fn main() {
    // Generate build metadata using shadow-rs
    shadow_rs::new().expect("Failed to generate shadow-rs build metadata");

    // The web page is built on its own (pnpm build in ui/app) and embedded as it is. rust-embed needs the
    // folder to exist; when it is empty, the queen serves no page.
    println!("cargo:rerun-if-changed=ui/app/dist");
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    std::fs::create_dir_all(Path::new(&manifest_dir).join("ui/app/dist")).expect("Failed to create ui/app/dist");
}
