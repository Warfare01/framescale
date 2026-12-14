// Put the icon and the version info inside framescale.exe, so Windows shows the
// right picture in Explorer, on the taskbar and on shortcuts.
//
// This needs rc.exe, from the Windows SDK. When it is missing, the build goes on
// without the resources: the program still works, it just has the plain icon.

use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    // 1. A path given by the caller.
    if let Ok(path) = std::env::var("RC_PATH") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }

    // 2. rc.exe already on PATH.
    for name in ["rc.exe", "rc"] {
        if Command::new(name)
            .arg("/?")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok()
        {
            return Some(PathBuf::from(name));
        }
    }

    // 3. The newest Windows SDK, x64 tools.
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut best: Option<(Vec<u32>, PathBuf)> = None;
    for entry in std::fs::read_dir(kits).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().to_string_lossy().to_string();
        let version: Vec<u32> = name
            .split('.')
            .filter_map(|part| part.parse::<u32>().ok())
            .collect();
        if version.len() != 4 {
            continue;
        }
        let candidate = entry.path().join("x64").join("rc.exe");
        if !candidate.is_file() {
            continue;
        }
        if best.as_ref().map(|(v, _)| version > *v).unwrap_or(true) {
            best = Some((version, candidate));
        }
    }
    best.map(|(_, path)| path)
}

fn main() {
    println!("cargo:rerun-if-changed=res/framescale.rc");
    println!("cargo:rerun-if-changed=assets/framescale.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RC_PATH");

    let rc = match find_rc() {
        Some(rc) => rc,
        None => {
            println!("cargo:warning=rc.exe introuvable : l'exe aura l'icone par defaut");
            return;
        }
    };

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("framescale.res");
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg(format!("/fo{}", out.display()))
        .arg("res/framescale.rc")
        .current_dir(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"))
        .status();

    match status {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg-bin=framescale={}", out.display());
        }
        _ => println!("cargo:warning=compilation des ressources echouee : icone par defaut"),
    }
}
