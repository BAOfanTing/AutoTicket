fn main() {
    if let Ok(ver) = std::env::var("AUTOTICKET_VERSION") {
        let trimmed = ver.trim().trim_start_matches(['v', 'V']);
        if !trimmed.is_empty() {
            println!("cargo:rustc-env=AUTOTICKET_APP_VERSION={trimmed}");
        }
    }
    println!("cargo:rerun-if-env-changed=AUTOTICKET_VERSION");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/icon.png");
    println!("cargo:rerun-if-changed=icons/32x32.png");
    println!("cargo:rerun-if-changed=icons/128x128.png");
    tauri_build::build();
}
