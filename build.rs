// Compile res/screenapp.rc (icône, manifeste DPI, infos de version) et l'attache au .exe.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=res");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("screenapp_res.o");
    let env_target = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if env_target == "gnu" {
        let windres = env::var("WINDRES").unwrap_or_else(|_| {
            if cfg!(windows) { "windres".into() } else { "x86_64-w64-mingw32-windres".into() }
        });
        let ok = Command::new(windres)
            .args(["-I", "res", "-i", "res/screenapp.rc", "-O", "coff", "-o"])
            .arg(&out)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg-bins={}", out.display());
        } else {
            println!("cargo:warning=windres introuvable : exe sans icône ni manifeste");
        }
    } else {
        // MSVC : rc.exe produit un .res que link.exe accepte directement.
        let res = out.with_extension("res");
        let ok = Command::new("rc")
            .args(["/nologo", "/fo"])
            .arg(&res)
            .arg("res/screenapp.rc")
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            println!("cargo:rustc-link-arg-bins={}", res.display());
        } else {
            println!("cargo:warning=rc.exe introuvable : exe sans icône ni manifeste");
        }
    }
}
