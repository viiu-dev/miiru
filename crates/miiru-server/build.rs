use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn emit_rerun_for_dir(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                emit_rerun_for_dir(&path);
            } else {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf();

    let client_dir = workspace_root.join("crates/miiru-client");
    let shared_dir = workspace_root.join("crates/miiru-shared");

    println!(
        "cargo:rerun-if-changed={}",
        client_dir.join("Cargo.toml").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        shared_dir.join("Cargo.toml").display()
    );
    for manifest in ["Cargo.toml", "Cargo.lock"] {
        println!(
            "cargo:rerun-if-changed={}",
            workspace_root.join(manifest).display()
        );
    }
    emit_rerun_for_dir(&client_dir.join("src"));
    emit_rerun_for_dir(&shared_dir.join("src"));
    println!("cargo:rerun-if-env-changed=MIIRU_SKIP_WASM_BUILD");

    if env::var("MIIRU_SKIP_WASM_BUILD").as_deref() == Ok("1") {
        return;
    }

    let pkg_out = manifest_dir.join("assets/pkg");
    fs::create_dir_all(&pkg_out).expect("create assets/pkg");

    for asset in ["aikyatchi.css", "aikyatchi.js"] {
        let source = workspace_root.join("vendor/aikyatchi/assets").join(asset);
        println!("cargo:rerun-if-changed={}", source.display());
        fs::copy(source, pkg_out.join(asset)).expect("package the client chart assets");
    }

    let wasm_target_dir = workspace_root.join("target/wasm-client-build");
    let cargo_bin = env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());

    let status = Command::new(cargo_bin)
        .current_dir(&workspace_root)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .args([
            "build",
            "--manifest-path",
            client_dir.join("Cargo.toml").to_str().unwrap(),
            "--target",
            "wasm32-unknown-unknown",
            "--release",
            "--target-dir",
            wasm_target_dir.to_str().unwrap(),
        ])
        .status()
        .expect("failed to invoke cargo for miiru-client wasm build");

    if !status.success() {
        panic!("miiru-client wasm32 build failed with status {status}");
    }

    let wasm_file = wasm_target_dir.join("wasm32-unknown-unknown/release/miiru_client.wasm");
    if !wasm_file.exists() {
        panic!("expected wasm output missing at {}", wasm_file.display());
    }

    let mut bindgen = wasm_bindgen_cli_support::Bindgen::new();
    bindgen
        .input_path(&wasm_file)
        .web(true)
        .expect("set wasm-bindgen web target")
        .omit_default_module_path(false)
        .out_name("miiru_client")
        .generate(&pkg_out)
        .expect("run wasm-bindgen");
}
