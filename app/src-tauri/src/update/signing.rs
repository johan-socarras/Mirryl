//! Signing release packages and checking their signatures.
//!
//! What is signed binds a package to its version, so an older signed package
//! cannot be passed off as a newer one, nor a newer one as an older one when
//! going back: `<context>\n<version>\n<BLAKE3 of the package, hex>`, where
//! the context names the app (`mirryl-update-v1`, `everwall-update-v1`) so a
//! signature made for one app never holds for another.
//!
//! This file is the same in Mirryl and in Everwall, and the signing tool
//! (`update-sign/`) builds it too, so the app and the tool can never disagree
//! on what a signature covers. It needs nothing but the four crates below.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use semver::Version;

/// The message signed for a package of `version` whose BLAKE3 is `hash`.
fn message(context: &str, version: &Version, hash: &blake3::Hash) -> String {
    format!("{context}\n{version}\n{}", hash.to_hex())
}

/// Signs a package: used by the signing tool, never by the app itself.
#[allow(dead_code)]
pub fn sign(context: &str, secret: &[u8; 32], version: &Version, package: &[u8]) -> String {
    let key = SigningKey::from_bytes(secret);
    let signature = key.sign(message(context, version, &blake3::hash(package)).as_bytes());
    hex::encode(signature.to_bytes())
}

/// The public key that goes with a private one, as hex.
#[allow(dead_code)]
pub fn public_key_of(secret: &[u8; 32]) -> String {
    hex::encode(SigningKey::from_bytes(secret).verifying_key().to_bytes())
}

/// Checks that `signature` (hex) was made with the private key of `public`
/// (hex) for this package of this version.
pub fn verify(context: &str, public: &str, version: &Version, package: &[u8], signature: &str) -> Result<(), String> {
    let public: [u8; 32] = hex::decode(public.trim())
        .ok()
        .and_then(|b| b.try_into().ok())
        .ok_or("the update key built into this app is not valid")?;
    let public = VerifyingKey::from_bytes(&public).map_err(|_| "the update key built into this app is not valid")?;
    let signature: [u8; 64] = hex::decode(signature.trim())
        .ok()
        .and_then(|b| b.try_into().ok())
        .ok_or("the signature of the package is not one")?;
    public
        .verify_strict(message(context, version, &blake3::hash(package)).as_bytes(), &Signature::from_bytes(&signature))
        .map_err(|_| format!("version {version} is not signed by the author of this app: it was not installed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: [u8; 32] = [42u8; 32];
    const CONTEXT: &str = "test-update-v1";

    #[test]
    fn a_signature_holds_only_for_its_package_its_version_its_app_and_its_key() {
        let public = public_key_of(&SECRET);
        let v = Version::parse("1.2.1").unwrap();
        let package = b"a package".as_slice();
        let signature = sign(CONTEXT, &SECRET, &v, package);
        verify(CONTEXT, &public, &v, package, &signature).unwrap();
        // Another package, another version (newer or older), another app,
        // another key, a damaged signature: no.
        assert!(verify(CONTEXT, &public, &v, b"another package", &signature).is_err());
        assert!(verify(CONTEXT, &public, &Version::parse("1.2.2").unwrap(), package, &signature).is_err());
        assert!(verify(CONTEXT, &public, &Version::parse("1.2.0").unwrap(), package, &signature).is_err());
        assert!(verify("other-update-v1", &public, &v, package, &signature).is_err());
        assert!(verify(CONTEXT, &public_key_of(&[7u8; 32]), &v, package, &signature).is_err());
        let mut damaged = signature.clone();
        damaged.replace_range(0..2, if &signature[0..2] == "00" { "11" } else { "00" });
        assert!(verify(CONTEXT, &public, &v, package, &damaged).is_err());
        assert!(verify(CONTEXT, &public, &v, package, "not hex").is_err());
    }
}
