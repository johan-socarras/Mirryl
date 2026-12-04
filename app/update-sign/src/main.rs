//! `mirryl-sign`: makes the key that release packages are signed with, and
//! signs them. Mirryl installs an update, or goes back to an older version,
//! only if the package's signature checks out against the public key built
//! into it (`src-tauri/src/update/update-key.pub`).
//!
//! ```text
//! mirryl-sign keygen [--key FILE]               once: makes the private key
//! mirryl-sign sign PACKAGE... [--key FILE]      writes PACKAGE.sig next to each
//! mirryl-sign verify PACKAGE...                 checks PACKAGE.sig with the built-in key
//! mirryl-sign public [--key FILE]               prints the public key
//! ```
//!
//! The private key is `%USERPROFILE%\Mirryl-keys\mirryl-update.key` (or
//! `~/Mirryl-keys/...`) unless `--key` or `MIRRYL_SIGN_KEY` says otherwise. It
//! must stay out of the repository and out of any synced folder; losing it
//! means the copies already installed can no longer update themselves.
//!
//! The version is read from the package's name, which is also how the app
//! finds the package in a release.

use std::path::{Path, PathBuf};

#[path = "../../src-tauri/src/update/signing.rs"]
mod signing;

use semver::Version;

/// What only differs between apps.
const APP: &str = "Mirryl";
const CONTEXT: &str = "mirryl-update-v1";
const PUBLIC_KEY: &str = include_str!("../../src-tauri/src/update/update-key.pub");
const KEY_ENV: &str = "MIRRYL_SIGN_KEY";
const KEY_DIR: &str = "Mirryl-keys";
const KEY_FILE: &str = "mirryl-update.key";
/// The packages a release carries, as (start, end) of their names around the version.
const PACKAGES: &[(&str, &str)] = &[("Mirryl_", "_x64-setup.exe"), ("Mirryl_", "_amd64.deb")];

type Result<T> = std::result::Result<T, String>;

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let key = match args.iter().position(|a| a == "--key") {
        Some(i) => {
            if i + 1 >= args.len() {
                return Err("--key needs a file".into());
            }
            let file = PathBuf::from(args.remove(i + 1));
            args.remove(i);
            file
        }
        None => default_key()?,
    };
    let (command, files) = args.split_first().ok_or_else(usage)?;
    match (command.as_str(), files.is_empty()) {
        ("keygen", true) => keygen(&key),
        ("public", true) => {
            println!("{}", signing::public_key_of(&read_key(&key)?));
            Ok(())
        }
        ("sign", false) => {
            let secret = read_key(&key)?;
            files.iter().try_for_each(|f| sign(&secret, Path::new(f)))
        }
        ("verify", false) => files.iter().try_for_each(|f| verify(Path::new(f))),
        _ => Err(usage()),
    }
}

fn usage() -> String {
    "usage: mirryl-sign keygen | sign PACKAGE... | verify PACKAGE... | public   [--key FILE]".into()
}

fn default_key() -> Result<PathBuf> {
    if let Some(file) = std::env::var_os(KEY_ENV).filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(file));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).ok_or("no home folder")?;
    Ok(Path::new(&home).join(KEY_DIR).join(KEY_FILE))
}

fn keygen(key: &Path) -> Result<()> {
    if key.exists() {
        return Err(format!("{} already exists: a new key would stop the installed copies from updating", key.display()));
    }
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).map_err(|e| format!("no randomness from the system: {e}"))?;
    if let Some(dir) = key.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    std::fs::write(key, hex::encode(secret)).map_err(|e| format!("write {}: {e}", key.display()))?;
    println!("Private key: {}  (keep a copy somewhere safe; never in the repository)", key.display());
    println!("Public key, for src-tauri/src/update/update-key.pub:");
    println!("{}", signing::public_key_of(&secret));
    Ok(())
}

fn read_key(key: &Path) -> Result<[u8; 32]> {
    let text = std::fs::read_to_string(key).map_err(|e| format!("read the private key {}: {e}", key.display()))?;
    hex::decode(text.trim())
        .ok()
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| format!("{} is not a {APP} signing key", key.display()))
}

fn version_of(package: &Path) -> Result<(String, Version)> {
    let name = package.file_name().and_then(|n| n.to_str()).ok_or("the package has no name")?.to_string();
    let version = PACKAGES
        .iter()
        .find_map(|(start, end)| name.strip_prefix(start).and_then(|n| n.strip_suffix(end)))
        .and_then(|v| Version::parse(v).ok())
        .ok_or_else(|| {
            let names: Vec<String> = PACKAGES.iter().map(|(s, e)| format!("{s}<version>{e}")).collect();
            format!("{name} is not named like a {APP} package ({})", names.join(", "))
        })?;
    Ok((name, version))
}

fn sign(secret: &[u8; 32], package: &Path) -> Result<()> {
    let (name, version) = version_of(package)?;
    let bytes = std::fs::read(package).map_err(|e| format!("read {}: {e}", package.display()))?;
    let signature = signing::sign(CONTEXT, secret, &version, &bytes);
    // The key must be the one the app trusts, or the signature is useless.
    signing::verify(CONTEXT, PUBLIC_KEY, &version, &bytes, &signature)
        .map_err(|_| format!("this key is not the one built into {APP} (update-key.pub); nothing was written"))?;
    let out = PathBuf::from(format!("{}.sig", package.display()));
    std::fs::write(&out, &signature).map_err(|e| format!("write {}: {e}", out.display()))?;
    println!("Signed {name} as version {version}: {}", out.display());
    Ok(())
}

fn verify(package: &Path) -> Result<()> {
    let (name, version) = version_of(package)?;
    let bytes = std::fs::read(package).map_err(|e| format!("read {}: {e}", package.display()))?;
    let sig = PathBuf::from(format!("{}.sig", package.display()));
    let signature = std::fs::read_to_string(&sig).map_err(|e| format!("read {}: {e}", sig.display()))?;
    signing::verify(CONTEXT, PUBLIC_KEY, &version, &bytes, &signature)?;
    println!("{name}: a good signature for version {version}");
    Ok(())
}
