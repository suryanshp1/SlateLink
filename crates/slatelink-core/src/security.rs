use crate::config::{set_owner_only_permissions, write_file_atomic_owner_only};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chrono::{DateTime, Utc};
use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedDevice {
    pub device_id: String,
    pub device_name: String,
    pub user_agent: String,
    pub token_hash: String,
    pub paired_at: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    pub last_ip: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IdentityFile {
    pkcs8_b64: String,
    created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OfflineLicensePayload {
    pub tier: String,
    pub email_hash: String,
    pub max_macs: u8,
    pub updates_until_unix: i64,
}

/// Verifies an offline Ed25519-signed license key (`SL1.<payload_b64>.<sig_b64>`).
pub fn verify_offline_license_key(
    license_key: &str,
    vendor_pubkey_bytes: &[u8],
) -> Option<OfflineLicensePayload> {
    let parts: Vec<&str> = license_key.trim().split('.').collect();
    if parts.len() != 3 || parts[0] != "SL1" {
        return None;
    }
    let payload_bytes = B64.decode(parts[1]).ok()?;
    let sig_bytes = B64.decode(parts[2]).ok()?;
    let verifier = UnparsedPublicKey::new(&ED25519, vendor_pubkey_bytes);
    verifier.verify(&payload_bytes, &sig_bytes).ok()?;
    serde_json::from_slice(&payload_bytes).ok()
}

pub fn compute_trial_days_remaining(created_at: DateTime<Utc>, now: DateTime<Utc>) -> u32 {
    let elapsed_days = (now - created_at).num_days().max(0) as u32;
    14u32.saturating_sub(elapsed_days)
}

pub struct SecurityManager {
    rng: SystemRandom,
    keypair: Ed25519KeyPair,
    pub created_at: DateTime<Utc>,
    pub host_fingerprint: String,
    pub host_pubkey_hex: String,
    pub pairing_nonce: String,
    trusted_path: PathBuf,
    trusted: HashMap<String, TrustedDevice>,
}

impl SecurityManager {
    pub fn load_or_create(data_dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(data_dir);
        let rng = SystemRandom::new();
        let identity_path = data_dir.join("host_identity.json");
        let trusted_path = data_dir.join("trusted_devices.json");

        let (keypair, created_at) = load_identity(&identity_path)
            .unwrap_or_else(|| create_and_save_identity(&rng, &identity_path));

        let pub_bytes = keypair.public_key().as_ref();
        let host_pubkey_hex = hex::encode(pub_bytes);
        let fp_digest = digest(&SHA256, pub_bytes);
        let host_fingerprint = hex::encode(&fp_digest.as_ref()[..8]);

        let pairing_nonce = random_hex(&rng, 16);
        let trusted = load_trusted(&trusted_path);

        Self {
            rng,
            keypair,
            created_at,
            host_fingerprint,
            host_pubkey_hex,
            pairing_nonce,
            trusted_path,
            trusted,
        }
    }

    pub fn rotate_pairing_nonce(&mut self) -> String {
        self.pairing_nonce = random_hex(&self.rng, 16);
        self.pairing_nonce.clone()
    }

    /// Deterministic 6-digit Short Authentication String (SAS) bound to host key,
    /// pairing nonce, and client request nonce so both Mac and mobile display identical digits.
    pub fn compute_sas(&self, client_nonce: &str, device_name: &str) -> String {
        let mut material = Vec::new();
        material.extend_from_slice(self.keypair.public_key().as_ref());
        material.extend_from_slice(self.pairing_nonce.as_bytes());
        material.extend_from_slice(client_nonce.as_bytes());
        material.extend_from_slice(device_name.as_bytes());
        let h = digest(&SHA256, &material);
        let bytes = h.as_ref();
        let num = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) % 1_000_000;
        format!("{:06}", num)
    }

    pub fn sign_challenge(&self, payload: &[u8]) -> String {
        B64.encode(self.keypair.sign(payload).as_ref())
    }

    pub fn issue_device_token(
        &mut self,
        device_id: &str,
        device_name: &str,
        user_agent: &str,
        ip: &str,
    ) -> String {
        let raw_token = random_hex(&self.rng, 32);
        let token_hash = hash_token(&raw_token);
        let now = Utc::now();
        self.trusted.insert(
            device_id.to_string(),
            TrustedDevice {
                device_id: device_id.to_string(),
                device_name: sanitize_display_label(device_name, 64),
                user_agent: sanitize_display_label(user_agent, 128),
                token_hash,
                paired_at: now,
                last_seen: now,
                last_ip: ip.to_string(),
            },
        );
        self.save_trusted();
        raw_token
    }

    pub fn verify_device_token(&mut self, token: &str, ip: &str) -> Option<TrustedDevice> {
        let (dev, dirty_json) = self.verify_device_token_deferred(token, ip)?;
        if let Some(json) = dirty_json {
            persist_trusted_json(&self.trusted_path, &json);
        }
        Some(dev)
    }

    /// Verifies a device token in memory and returns an optional serialized JSON snapshot
    /// when `last_seen` / `last_ip` changed, so callers can perform `fsync` outside mutex locks.
    pub fn verify_device_token_deferred(
        &mut self,
        token: &str,
        ip: &str,
    ) -> Option<(TrustedDevice, Option<String>)> {
        let candidate_hash = hash_token(token);
        let candidate_bytes = candidate_hash.as_bytes();
        let matched_id = self.trusted.values().find_map(|dev| {
            if constant_time_eq(dev.token_hash.as_bytes(), candidate_bytes) {
                Some(dev.device_id.clone())
            } else {
                None
            }
        })?;
        let (snapshot, should_persist) = {
            let dev = self.trusted.get_mut(&matched_id)?;
            let now = Utc::now();
            let ip_changed = dev.last_ip != ip;
            let stale = (now - dev.last_seen).num_seconds() >= 60;
            dev.last_seen = now;
            dev.last_ip = ip.to_string();
            (dev.clone(), ip_changed || stale)
        };
        let dirty_json = if should_persist {
            serde_json::to_string_pretty(&self.trusted).ok()
        } else {
            None
        };
        Some((snapshot, dirty_json))
    }

    pub fn trusted_path(&self) -> &Path {
        &self.trusted_path
    }

    pub fn list_trusted(&self) -> Vec<TrustedDevice> {
        let mut items: Vec<_> = self.trusted.values().cloned().collect();
        items.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        items
    }

    pub fn revoke_device(&mut self, device_id: &str) -> bool {
        let removed = self.trusted.remove(device_id).is_some();
        if removed {
            self.save_trusted();
        }
        removed
    }

    pub fn pairing_qr_payload(&self, base_url: &str) -> String {
        format!(
            "{}?fp={}&nonce={}",
            base_url.trim_end_matches('/'),
            &self.host_fingerprint,
            &self.pairing_nonce
        )
    }

    fn save_trusted(&self) {
        if let Ok(json) = serde_json::to_string_pretty(&self.trusted) {
            persist_trusted_json(&self.trusted_path, &json);
        }
    }
}

pub fn persist_trusted_json(path: &Path, json: &str) {
    if write_file_atomic_owner_only(path, json.as_bytes()).is_ok() {
        set_owner_only_permissions(path);
    }
}

fn load_identity(path: &Path) -> Option<(Ed25519KeyPair, DateTime<Utc>)> {
    let raw = std::fs::read_to_string(path).ok()?;
    let file: IdentityFile = serde_json::from_str(&raw).ok()?;
    let pkcs8 = B64.decode(file.pkcs8_b64).ok()?;
    let kp = Ed25519KeyPair::from_pkcs8(&pkcs8).ok()?;
    Some((kp, file.created_at))
}

fn create_and_save_identity(rng: &SystemRandom, path: &Path) -> (Ed25519KeyPair, DateTime<Utc>) {
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(rng).expect("system RNG failed for Ed25519");
    let created_at = Utc::now();
    let file = IdentityFile {
        pkcs8_b64: B64.encode(pkcs8.as_ref()),
        created_at,
    };
    if let Ok(json) = serde_json::to_string_pretty(&file) {
        if write_file_atomic_owner_only(path, json.as_bytes()).is_ok() {
            set_owner_only_permissions(path);
        }
    }
    (
        Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("valid generated PKCS#8"),
        created_at,
    )
}

fn load_trusted(path: &Path) -> HashMap<String, TrustedDevice> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn random_hex(rng: &SystemRandom, num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    rng.fill(&mut buf).expect("CSPRNG failure");
    hex::encode(buf)
}

pub fn hash_token(token: &str) -> String {
    let h = digest(&SHA256, token.as_bytes());
    hex::encode(h.as_ref())
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Strictly neutralizes path traversal (`../`, absolute paths, null bytes, control chars).
pub fn sanitize_filename(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("upload.bin")
        .trim();
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '/' && *c != '\\' && *c != '\0')
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ' | '(' | ')') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == ' ').to_string();
    if trimmed.is_empty() {
        "file.bin".to_string()
    } else if trimmed.len() > 140 {
        trimmed[..140].to_string()
    } else {
        trimmed
    }
}

pub fn sanitize_display_label(raw: &str, max_len: usize) -> String {
    let s: String = raw
        .chars()
        .filter(|c| !c.is_control())
        .take(max_len)
        .collect();
    let t = s.trim();
    if t.is_empty() {
        "Unknown Device".to_string()
    } else {
        t.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sas_is_deterministic_and_six_digits() {
        let tmp = std::env::temp_dir().join(format!("slatelink-sec-{}", uuid::Uuid::new_v4()));
        let mut mgr = SecurityManager::load_or_create(&tmp);
        let a = mgr.compute_sas("abc123", "iPad Pro");
        let b = mgr.compute_sas("abc123", "iPad Pro");
        assert_eq!(a.len(), 6);
        assert!(a.chars().all(|c| c.is_ascii_digit()));
        assert_eq!(a, b);
        mgr.rotate_pairing_nonce();
        let c = mgr.compute_sas("abc123", "iPad Pro");
        assert_ne!(a, c);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn token_issue_verify_and_revoke() {
        let tmp = std::env::temp_dir().join(format!("slatelink-tok-{}", uuid::Uuid::new_v4()));
        let mut mgr = SecurityManager::load_or_create(&tmp);
        let tok = mgr.issue_device_token("dev-1", "Pixel Tablet", "Chrome", "192.168.1.44");
        assert!(mgr.verify_device_token(&tok, "192.168.1.45").is_some());
        assert!(mgr.verify_device_token("wrong", "192.168.1.45").is_none());
        assert!(mgr.revoke_device("dev-1"));
        assert!(mgr.verify_device_token(&tok, "192.168.1.45").is_none());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn sanitizes_traversal_filenames() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("..\\..\\secret.txt"), "secret.txt");
        assert_eq!(
            sanitize_filename("report final (2).pdf"),
            "report final (2).pdf"
        );
        assert_eq!(sanitize_filename("   ...  "), "file.bin");
    }

    #[test]
    fn verifies_offline_ed25519_license_and_trial_window() {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let payload = OfflineLicensePayload {
            tier: "lifetime_pro".to_string(),
            email_hash: "abc123".to_string(),
            max_macs: 3,
            updates_until_unix: 2_000_000_000,
        };
        let pbytes = serde_json::to_vec(&payload).unwrap();
        let sig = kp.sign(&pbytes);
        let key = format!("SL1.{}.{}", B64.encode(&pbytes), B64.encode(sig.as_ref()));
        let verified = verify_offline_license_key(&key, kp.public_key().as_ref()).unwrap();
        assert_eq!(verified.tier, "lifetime_pro");
        assert!(verify_offline_license_key("SL1.bad.sig", kp.public_key().as_ref()).is_none());

        let now = Utc::now();
        assert_eq!(
            compute_trial_days_remaining(now - chrono::Duration::days(5), now),
            9
        );
        assert_eq!(
            compute_trial_days_remaining(now - chrono::Duration::days(30), now),
            0
        );
    }
}
