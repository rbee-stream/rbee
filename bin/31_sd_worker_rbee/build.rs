// Generate build metadata using shadow-rs

fn main() {
    shadow_rs::ShadowBuilder::builder()
        .build()
        .expect("Failed to generate shadow-rs build metadata");
}
