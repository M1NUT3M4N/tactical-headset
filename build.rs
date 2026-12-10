use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/tactical_headset.ico");

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let obj_path = out_dir.join("app_icon.o");

    if let Ok(status) = Command::new("windres")
        .args(["assets/app.rc", "-O", "coff", "-o"])
        .arg(&obj_path)
        .status()
    {
        if status.success() {
            println!("cargo:rustc-link-arg={}", obj_path.display());
        }
    }
}
