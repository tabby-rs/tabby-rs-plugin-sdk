//! Signing in minisign's formats (https://jedisct1.github.io/minisign/), so that the `minisign`
//! tool reads the keys and verifies the signatures too, and so does the application (the plugin
//! index and its updates).
//!
//! - [`keygen`] creates a key pair: the secret key is written to a new file (unencrypted,
//!   minisign's format for keys without a password; only the user can read it on Unix), the
//!   public key is returned
//! - [`sign`] writes `<file>.minisig`, a prehashed Ed25519 signature (`ED`, minisign's default)

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use blake2::Digest as _;
use ed25519_dalek::{Signer as _, SigningKey};

/// Signature algorithm of keys (Ed25519) and of signatures (Ed25519 of the BLAKE2b-512 hash).
const KEY_ALG: &[u8; 2] = b"Ed";
const SIGNATURE_ALG: &[u8; 2] = b"ED";
/// Key derivation of an unencrypted secret key, and the BLAKE2b checksum of the secret key.
const KDF_NONE: [u8; 2] = [0, 0];
const CHECKSUM_ALG: &[u8; 2] = b"B2";
/// Length of a secret key: the algorithms, the unused salt and limits of the key derivation (32,
/// 8 and 8 bytes), the key id, the Ed25519 secret and public keys and the checksum.
const SECRET_LEN: usize = 6 + 48 + 8 + 64 + 32;

/// A new key pair, its secret key written to the new file `path`.
pub struct KeyPair {
    /// The base64 minisign public key.
    pub public_key: String,
    /// The key id as minisign prints it.
    pub id: String,
}

pub fn keygen(path: &Path) -> Result<KeyPair> {
    let mut seed = [0u8; 32];
    let mut id = [0u8; 8];
    getrandom::fill(&mut seed).and_then(|()| getrandom::fill(&mut id)).map_err(|error| anyhow::anyhow!("random: {error}"))?;
    let key = SigningKey::from_bytes(&seed);
    seed.fill(0);
    let mut sk = [0u8; 64];
    sk[..32].copy_from_slice(key.as_bytes());
    sk[32..].copy_from_slice(key.verifying_key().as_bytes());
    let mut secret = Vec::with_capacity(SECRET_LEN);
    secret.extend_from_slice(KEY_ALG);
    secret.extend_from_slice(&KDF_NONE);
    secret.extend_from_slice(CHECKSUM_ALG);
    secret.extend_from_slice(&[0; 48]);
    secret.extend_from_slice(&id);
    secret.extend_from_slice(&sk);
    secret.extend_from_slice(&checksum(&id, &sk));
    sk.fill(0);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path).with_context(|| format!("creating {}", path.display()))?;
    writeln!(file, "untrusted comment: tabby-rs update signing key (unencrypted minisign secret key)\n{}", BASE64.encode(&secret))?;
    secret.fill(0);
    Ok(KeyPair { public_key: public_key(&key, &id), id: key_id(&id) })
}

/// The text of the secret key `key`: the file, or standard input for `-`.
pub fn read_secret(key: &str) -> Result<String> {
    let mut text = String::new();
    if key == "-" {
        std::io::stdin().read_to_string(&mut text).context("reading the secret key from stdin")?;
    } else {
        text = std::fs::read_to_string(key).with_context(|| format!("reading {key}"))?;
    }
    Ok(text)
}

/// Signs `file` with the secret key read from `key` (a file, `-` for stdin) into
/// `<file>.minisig`; returns that file and the key id.
pub fn sign(key: &str, file: &Path) -> Result<(PathBuf, String)> {
    let secret = read_secret(key)?;
    let message = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    let name = file.file_name().context("file name")?.to_string_lossy();
    let (signature, id) = signature(&secret, &message, &name)?;
    let mut out = file.as_os_str().to_owned();
    out.push(".minisig");
    let out = PathBuf::from(out);
    std::fs::write(&out, signature).with_context(|| format!("writing {}", out.display()))?;
    Ok((out, id))
}

/// The text of the `.minisig` file of `message` (the contents of file `name`) signed with the
/// secret key `secret` (the text of its file), and the key id: the signature of the BLAKE2b-512
/// hash of `message`, and the signature of that signature followed by the trusted comment.
pub fn signature(secret: &str, message: &[u8], name: &str) -> Result<(String, String)> {
    let (key, id) = parse_secret(secret)?;
    let timestamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH)?.as_secs();
    let trusted = format!("timestamp:{timestamp}\tfile:{name}\thashed");
    let signature = key.sign(&blake2::Blake2b512::digest(message)).to_bytes();
    let global = key.sign(&[&signature[..], trusted.as_bytes()].concat()).to_bytes();
    let text = format!(
        "untrusted comment: signature from tabby-rs update signing key\n{}\ntrusted comment: {trusted}\n{}\n",
        BASE64.encode([&SIGNATURE_ALG[..], &id, &signature].concat()),
        BASE64.encode(global)
    );
    Ok((text, key_id(&id)))
}

/// The base64 minisign public key of the secret key `secret` (the text of its file).
pub fn public_key_of(secret: &str) -> Result<String> {
    let (key, id) = parse_secret(secret)?;
    Ok(public_key(&key, &id))
}

/// The base64 line of a minisign public key.
fn public_key(key: &SigningKey, id: &[u8; 8]) -> String {
    BASE64.encode([&KEY_ALG[..], id, key.verifying_key().as_bytes()].concat())
}

/// The key id as minisign prints it.
fn key_id(id: &[u8; 8]) -> String {
    format!("{:016X}", u64::from_le_bytes(*id))
}

/// BLAKE2b-256 of the algorithm, the key id and the secret key.
fn checksum(id: &[u8; 8], sk: &[u8; 64]) -> [u8; 32] {
    blake2::Blake2b256::new().chain_update(KEY_ALG).chain_update(id).chain_update(sk).finalize().into()
}

/// The key and key id of an unencrypted minisign secret key file (or of its base64 line alone).
fn parse_secret(text: &str) -> Result<(SigningKey, [u8; 8])> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty() && !line.starts_with("untrusted comment:")).context("empty secret key")?;
    let secret = BASE64.decode(line).context("secret key is not base64")?;
    if secret.len() != SECRET_LEN || &secret[..2] != KEY_ALG || &secret[4..6] != CHECKSUM_ALG {
        bail!("not a minisign Ed25519 secret key");
    }
    if secret[2..4] != KDF_NONE {
        bail!("the secret key is encrypted; use an unencrypted key");
    }
    let id: [u8; 8] = secret[54..62].try_into()?;
    let sk: [u8; 64] = secret[62..126].try_into()?;
    if checksum(&id, &sk)[..] != secret[126..] {
        bail!("secret key checksum mismatch");
    }
    let key = SigningKey::from_bytes(sk[..32].try_into()?);
    if key.verifying_key().as_bytes()[..] != sk[32..] {
        bail!("secret key does not match its public key");
    }
    Ok((key, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_with_generated_keys() {
        let dir = std::env::temp_dir().join(format!("tabby-plugin-sign-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let key_file = dir.join("key");
        let pair = keygen(&key_file).unwrap();
        // An existing key is never overwritten.
        assert!(keygen(&key_file).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&key_file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let text = std::fs::read_to_string(&key_file).unwrap();
        let (key, id) = parse_secret(&text).unwrap();
        assert_eq!((public_key_of(&text).unwrap(), key_id(&id)), (pair.public_key.clone(), pair.id.clone()));
        // The base64 line alone, as a CI secret may hold it.
        assert_eq!(parse_secret(text.lines().nth(1).unwrap()).unwrap().1, id);
        let sums = dir.join("SHA256SUMS");
        std::fs::write(&sums, "aaaa  a.tar.gz\n").unwrap();
        let (out, signed_by) = sign(key_file.to_str().unwrap(), &sums).unwrap();
        assert_eq!((out.clone(), signed_by), (dir.join("SHA256SUMS.minisig"), pair.id));
        let lines: Vec<String> = std::fs::read_to_string(&out).unwrap().lines().map(str::to_string).collect();
        assert!(lines[2].starts_with("trusted comment: timestamp:") && lines[2].ends_with("\tfile:SHA256SUMS\thashed"));
        let signature = BASE64.decode(&lines[1]).unwrap();
        assert_eq!((&signature[..2], &signature[2..10]), (&b"ED"[..], &id[..]));
        let verifying = key.verifying_key();
        let ed = ed25519_dalek::Signature::from_slice(&signature[10..]).unwrap();
        verifying.verify_strict(&blake2::Blake2b512::digest(b"aaaa  a.tar.gz\n"), &ed).unwrap();
        let trusted = lines[2].strip_prefix("trusted comment: ").unwrap();
        let global = ed25519_dalek::Signature::from_slice(&BASE64.decode(&lines[3]).unwrap()).unwrap();
        verifying.verify_strict(&[&signature[10..], trusted.as_bytes()].concat(), &global).unwrap();
        // A damaged or encrypted key is refused.
        let mut secret = BASE64.decode(text.lines().nth(1).unwrap()).unwrap();
        secret[70] ^= 1;
        assert!(parse_secret(&BASE64.encode(&secret)).unwrap_err().to_string().contains("checksum"));
        secret[70] ^= 1;
        secret[2..4].copy_from_slice(b"Sc");
        assert!(parse_secret(&BASE64.encode(&secret)).unwrap_err().to_string().contains("encrypted"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
