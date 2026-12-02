//! Bind receipts to source bytes present when this executable is built.
//!
//! Ported from intent-cli's build.rs. The source bundle covers the telos
//! workspace (every `telos-*` member directory plus the root manifests) where
//! the original covered `crates/`; the instrument bundle covers this binary's
//! `evaluation` code. `Cargo.lock` is optional because telos does not commit one.
use std::path::Path;
#[path = "../telos-core/src/store/hash.rs"]
#[allow(dead_code)]
mod hash;

fn collect(root: &Path, here: &Path, bytes: &mut Vec<u8>) -> std::io::Result<()> {
    let mut entries = std::fs::read_dir(here)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    println!("cargo:rerun-if-changed={}", here.display());
    for entry in entries {
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect(root, &entry.path(), bytes)?;
        } else if kind.is_file() {
            println!("cargo:rerun-if-changed={}", entry.path().display());
            bytes.extend_from_slice(
                entry
                    .path()
                    .strip_prefix(root)
                    .unwrap()
                    .as_os_str()
                    .as_encoded_bytes(),
            );
            bytes.push(0);
            bytes.extend_from_slice(&std::fs::read(entry.path())?);
            bytes.push(0);
        }
    }
    Ok(())
}

fn main() -> std::io::Result<()> {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("Cargo sets manifest directory");
    let root = Path::new(&manifest).join("..").canonicalize()?;
    let mut source = Vec::new();
    let mut members = std::fs::read_dir(&root)?.collect::<Result<Vec<_>, _>>()?;
    members.sort_by_key(|entry| entry.file_name());
    for entry in members {
        let is_member = entry.file_name().to_string_lossy().starts_with("telos-");
        if is_member && entry.file_type()?.is_dir() {
            collect(&root, &entry.path(), &mut source)?;
        }
    }
    for path in ["Cargo.toml", "Cargo.lock"] {
        let file = root.join(path);
        if !file.is_file() {
            continue;
        }
        println!("cargo:rerun-if-changed={}", file.display());
        source.extend_from_slice(path.as_bytes());
        source.push(0);
        source.extend_from_slice(&std::fs::read(&file)?);
        source.push(0);
    }
    let mut instrument = Vec::new();
    collect(
        &root,
        &Path::new(&manifest).join("src/bin/telos-runtime/evaluation"),
        &mut instrument,
    )?;
    println!(
        "cargo:rustc-env=INTENT_SOURCE_SHA256={}",
        hash::sha256_hex(&source)
    );
    println!(
        "cargo:rustc-env=INTENT_INSTRUMENT_SHA256={}",
        hash::sha256_hex(&instrument)
    );
    Ok(())
}
