
//! License system v0.2. See LICENSE.md.
//! Key format: OMNI-<TIER>-<expiry_unix>-<device_limit>-<sig>
//! sig = HMAC-SHA256(payload, ISSUER_SECRET) truncated to 32 hex chars.
//! HONEST SECURITY NOTE: HMAC is symmetric — anyone with the client could
//! extract the secret. This is a v0.2 issuer/dev mechanism ONLY. Final
//! production MUST migrate to Ed25519 (issuer holds private key, client
//! only verifies with a public key). See LICENSE.md.
use crate::analyzer::hash::sha256;
use crate::{OmniError, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const ISSUER_SECRET: &[u8] = b"omnidrive-dev-issuer-secret-REPLACE-BEFORE-RELEASE";
pub const TRIAL_DAYS: u64 = 14;

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8;32] {
    let mut k = if key.len() > 64 { sha256(key).to_vec() } else { key.to_vec() };
    k.resize(64, 0);
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let mut inner = ipad; inner.extend_from_slice(msg);
    let ih = sha256(&inner);
    let mut outer = opad; outer.extend_from_slice(&ih);
    sha256(&outer)
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Tier { Free, Trial, Premium, Vip, Dev }
impl Tier {
    pub fn as_str(&self) -> &'static str { match self { Self::Free=>"FREE", Self::Trial=>"TRIAL", Self::Premium=>"PREMIUM", Self::Vip=>"VIP", Self::Dev=>"DEV" } }
    pub fn parse(s: &str) -> Result<Self> { match s.to_ascii_uppercase().as_str() { "FREE"=>Ok(Self::Free), "TRIAL"=>Ok(Self::Trial), "PREMIUM"=>Ok(Self::Premium), "VIP"=>Ok(Self::Vip), "DEV"=>Ok(Self::Dev), _=>Err(OmniError::Invalid(format!("unknown tier {s}"))) } }
    /// Rank for "at least" comparisons. Trial ranks as Premium (full Premium taste).
    pub fn rank(&self) -> u8 { match self { Self::Free=>0, Self::Trial=>2, Self::Premium=>2, Self::Vip=>3, Self::Dev=>4 } }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Feature { Encryption, Scheduler, SyncFull, Mount, AnalyzerWrite, HybridPool, RemoteControl, Logs, PriorityUpdates, Unlimited }
impl Feature { pub fn name(&self)->&'static str { match self { Self::Encryption=>"encryption", Self::Scheduler=>"scheduler", Self::SyncFull=>"sync_full", Self::Mount=>"mount", Self::AnalyzerWrite=>"analyzer_write", Self::HybridPool=>"hybrid_pool", Self::RemoteControl=>"remote_control", Self::Logs=>"logs", Self::PriorityUpdates=>"priority_updates", Self::Unlimited=>"unlimited" } } }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Features { pub encryption: bool, pub scheduler: bool, pub sync_full: bool, pub analyzer_write: bool, pub hybrid_pool: bool, pub remote_control: bool, pub logs: bool, pub priority_updates: bool }
impl Features {
    pub fn has(&self, f: Feature) -> bool { match f { Feature::Encryption=>self.encryption, Feature::Scheduler=>self.scheduler, Feature::SyncFull=>self.sync_full, Feature::AnalyzerWrite=>self.analyzer_write, Feature::HybridPool=>self.hybrid_pool, Feature::RemoteControl=>self.remote_control, Feature::Logs=>self.logs, Feature::PriorityUpdates=>self.priority_updates, Feature::Mount=>true, Feature::Unlimited=>self.encryption && self.hybrid_pool } }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Limits { pub max_accounts_per_provider: Option<usize>, pub max_simultaneous_transfers: Option<usize>, pub max_pools: Option<usize>, pub max_clusters: Option<usize>, pub max_accounts_per_cluster: Option<usize>, pub max_mounts: Option<usize>, pub max_devices: Option<usize>, pub analyzer_read_only: bool }
fn lim(a:Option<usize>,t:Option<usize>,p:Option<usize>,c:Option<usize>,ca:Option<usize>,m:Option<usize>,d:Option<usize>,ro:bool)->Limits{ Limits{max_accounts_per_provider:a,max_simultaneous_transfers:t,max_pools:p,max_clusters:c,max_accounts_per_cluster:ca,max_mounts:m,max_devices:d,analyzer_read_only:ro} }
const U: Option<usize> = None;
fn s(n:usize)->Option<usize>{Some(n)}
/// Explicit feature table per tier (single source of truth).
pub fn features_for(tier: Tier) -> Features {
    match tier {
        Tier::Free => Features{encryption:false,scheduler:false,sync_full:false,analyzer_write:false,hybrid_pool:false,remote_control:false,logs:false,priority_updates:false},
        Tier::Trial | Tier::Premium => Features{encryption:true,scheduler:true,sync_full:true,analyzer_write:true,hybrid_pool:false,remote_control:false,logs:false,priority_updates:false},
        Tier::Vip => Features{encryption:true,scheduler:true,sync_full:true,analyzer_write:true,hybrid_pool:true,remote_control:true,logs:false,priority_updates:true},
        Tier::Dev => Features{encryption:true,scheduler:true,sync_full:true,analyzer_write:true,hybrid_pool:true,remote_control:true,logs:true,priority_updates:true},
    }
}
pub fn limits_for(tier: Tier) -> Limits {
    match tier {
        Tier::Free => lim(s(1), s(2), s(1), s(1), s(3), s(1), s(1), true),
        Tier::Trial => lim(U, U, U, U, U, U, s(2), false),
        Tier::Premium => lim(U, U, U, U, U, U, s(2), false),
        Tier::Vip => lim(U, U, U, U, U, U, s(5), false),
        Tier::Dev => lim(U, U, U, U, U, U, U, false),
    }
}
pub fn required_tier(f: Feature) -> Tier { match f { Feature::Logs=>Tier::Dev, Feature::HybridPool|Feature::RemoteControl|Feature::PriorityUpdates=>Tier::Vip, Feature::Mount=>Tier::Free, _=>Tier::Premium } }

#[derive(Debug, Clone, PartialEq)]
pub enum LicenseError { UpgradeRequired{ feature: String, required: Tier }, InvalidKey(String), Expired, Tampered(String) }
impl std::fmt::Display for LicenseError { fn fmt(&self, f:&mut std::fmt::Formatter)->std::fmt::Result { match self { Self::UpgradeRequired{feature,required}=>write!(f,"feature '{feature}' requires tier {}", required.as_str()), Self::InvalidKey(m)=>write!(f,"invalid license key: {m}"), Self::Expired=>write!(f,"license expired"), Self::Tampered(m)=>write!(f,"license/trial tampered: {m}") } } }
impl std::error::Error for LicenseError {}
impl From<LicenseError> for OmniError { fn from(e: LicenseError)->Self{ OmniError::Invalid(e.to_string()) } }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LicenseKeyInfo { pub tier: Tier, pub expiry_unix: u64, pub device_limit: usize }
fn sign(payload: &str, secret: &[u8]) -> String { crate::hex_encode(&hmac_sha256(secret, payload.as_bytes()))[..32].to_string() }
pub fn issue_key(tier: Tier, expiry_unix: u64, device_limit: usize) -> String { issue_key_with_secret(tier, expiry_unix, device_limit, ISSUER_SECRET) }
pub fn issue_key_with_secret(tier: Tier, expiry_unix: u64, device_limit: usize, secret: &[u8]) -> String {
    let payload = format!("OMNI-{}-{}-{}", tier.as_str(), expiry_unix, device_limit);
    format!("{}-{}", payload, sign(&payload, secret))
}
pub fn parse_key(key: &str) -> std::result::Result<(LicenseKeyInfo, String, String), LicenseError> {
    let parts: Vec<&str> = key.trim().split('-').collect();
    if parts.len() != 5 || parts[0] != "OMNI" { return Err(LicenseError::InvalidKey("expected OMNI-<TIER>-<expiry>-<devices>-<sig>".into())); }
    let tier = Tier::parse(parts[1]).map_err(|e| LicenseError::InvalidKey(e.to_string()))?;
    let expiry_unix: u64 = parts[2].parse().map_err(|_| LicenseError::InvalidKey("bad expiry".into()))?;
    let device_limit: usize = parts[3].parse().map_err(|_| LicenseError::InvalidKey("bad device limit".into()))?;
    Ok((LicenseKeyInfo{tier, expiry_unix, device_limit}, format!("OMNI-{}-{}-{}", parts[1].to_ascii_uppercase(), expiry_unix, device_limit), parts[4].to_string()))
}
pub fn verify_key(key: &str, now_unix: u64) -> std::result::Result<LicenseKeyInfo, LicenseError> { verify_key_with_secret(key, now_unix, ISSUER_SECRET) }
pub fn verify_key_with_secret(key: &str, now_unix: u64, secret: &[u8]) -> std::result::Result<LicenseKeyInfo, LicenseError> {
    let (info, payload, sig) = parse_key(key)?;
    if sign(&payload, secret) != sig { return Err(LicenseError::Tampered("signature mismatch".into())); }
    if info.expiry_unix != 0 && info.expiry_unix < now_unix { return Err(LicenseError::Expired); }
    Ok(info)
}

// ---------- License state / gate ----------
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LicenseFile { pub key: String, pub activated_unix: u64 }
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EffectiveLicense { pub tier: Tier, pub source: String, pub expiry_unix: u64, pub device_limit: usize }
pub fn save_license(path: &Path, key: &str, now: u64) -> Result<()> { if let Some(p)=path.parent(){std::fs::create_dir_all(p)?;} Ok(std::fs::write(path, serde_json::to_string_pretty(&LicenseFile{key:key.trim().into(), activated_unix:now})?)?) }
pub fn load_license_key(path: &Path) -> Option<String> { std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<LicenseFile>(&t).ok()).map(|f| f.key) }

#[derive(Debug, Clone)]
pub struct FeatureGate { pub effective: EffectiveLicense }
impl FeatureGate {
    pub fn new(tier: Tier) -> Self { Self{ effective: EffectiveLicense{tier, source:"direct".into(), expiry_unix:0, device_limit: limits_for(tier).max_devices.unwrap_or(0)} } }
    pub fn require(&self, f: Feature) -> std::result::Result<(), LicenseError> {
        if features_for(self.effective.tier).has(f) { Ok(()) } else { Err(LicenseError::UpgradeRequired{ feature: f.name().into(), required: required_tier(f) }) }
    }
    pub fn check_count(&self, f_name: &str, current: usize, limit: Option<usize>) -> std::result::Result<(), LicenseError> {
        match limit { None=>Ok(()), Some(max) if current < max => Ok(()), Some(_)=>Err(LicenseError::UpgradeRequired{feature: format!("{f_name} limit reached"), required: Tier::Premium}) }
    }
    pub fn check_mounts(&self, active: usize) -> std::result::Result<(), LicenseError> { self.check_count("mount", active, limits_for(self.effective.tier).max_mounts) }
}

// ---------- Trial ----------
pub fn machine_id() -> String {
    let host = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
        .or_else(|| std::fs::read_to_string("/proc/sys/kernel/hostname").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "unknown-host".into());
    format!("{}-{}-{}", host, std::env::consts::OS, std::env::consts::ARCH)
}
fn chain(first_run: u64, mid: &str) -> String { crate::analyzer::hash::sha256_hex(format!("{first_run}:{mid}").as_bytes()) }
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrialState { pub first_run_unix: u64, pub machine_id: String, pub chain_hash: String }
#[derive(Debug, Clone, PartialEq)]
pub enum TrialStatus { NotStarted, Active{ days_left: u64 }, Expired, Tampered }
pub fn trial_start(path: &Path, now: u64) -> Result<TrialState> {
    if let Ok(t) = std::fs::read_to_string(path) { if let Ok(st) = serde_json::from_str::<TrialState>(&t) { return Ok(st); } }
    let mid = machine_id(); let st = TrialState{ first_run_unix: now, machine_id: mid.clone(), chain_hash: chain(now, &mid) };
    if let Some(p)=path.parent(){std::fs::create_dir_all(p)?;} std::fs::write(path, serde_json::to_string_pretty(&st)?)?; Ok(st)
}
pub fn trial_status(path: &Path, now: u64) -> TrialStatus {
    let Ok(t) = std::fs::read_to_string(path) else { return TrialStatus::NotStarted };
    let Ok(st) = serde_json::from_str::<TrialState>(&t) else { return TrialStatus::Tampered };
    if st.chain_hash != chain(st.first_run_unix, &st.machine_id) { return TrialStatus::Tampered; }
    let elapsed_days = now.saturating_sub(st.first_run_unix) / 86400;
    if elapsed_days >= TRIAL_DAYS { TrialStatus::Expired } else { TrialStatus::Active{ days_left: TRIAL_DAYS - elapsed_days } }
}
/// Folder data aplikasi.
///
/// On Windows `USERPROFILE` wins: `HOME` is often set to a POSIX-style path
/// (e.g. `/c/Users/me` inside Git Bash), which would resolve to
/// `C:\c\Users\me` and split the state between CLI and desktop app.
pub fn default_data_dir() -> PathBuf {
    let home = if cfg!(windows) {
        std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".into())
    } else {
        std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".into())
    };
    PathBuf::from(home).join(".omnidrive")
}
pub fn resolve_effective(license_path: &Path, trial_path: &Path, now: u64) -> EffectiveLicense {
    if let Some(key) = load_license_key(license_path) { if let Ok(info) = verify_key(&key, now) { return EffectiveLicense{ tier: info.tier, source: "license-key".into(), expiry_unix: info.expiry_unix, device_limit: info.device_limit }; } }
    match trial_status(trial_path, now) { TrialStatus::Active{..} => EffectiveLicense{ tier: Tier::Trial, source: "trial".into(), expiry_unix: 0, device_limit: 2 }, _ => EffectiveLicense{ tier: Tier::Free, source: "free".into(), expiry_unix: 0, device_limit: 1 } }
}

#[cfg(test)] mod tests {
    use super::*;
    fn tmp(n:&str)->PathBuf{ std::env::temp_dir().join(format!("omni-lic-{}-{n}", std::process::id())) }
    #[test] fn free_denied_encryption_premium_ok(){ assert!(FeatureGate::new(Tier::Free).require(Feature::Encryption).is_err()); assert!(FeatureGate::new(Tier::Premium).require(Feature::Encryption).is_ok()); assert!(FeatureGate::new(Tier::Trial).require(Feature::Scheduler).is_ok()); }
    #[test] fn dev_all_and_logs_vip_not_logs(){ let d=FeatureGate::new(Tier::Dev); for f in [Feature::Encryption,Feature::Scheduler,Feature::HybridPool,Feature::RemoteControl,Feature::Logs,Feature::PriorityUpdates]{ assert!(d.require(f).is_ok(), "{f:?}"); } assert!(FeatureGate::new(Tier::Vip).require(Feature::Logs).is_err()); assert!(FeatureGate::new(Tier::Vip).require(Feature::HybridPool).is_ok()); }
    #[test] fn vip_device_limit_is_five(){ assert_eq!(limits_for(Tier::Vip).max_devices, Some(5)); assert_eq!(limits_for(Tier::Free).max_mounts, Some(1)); assert_eq!(limits_for(Tier::Free).max_accounts_per_cluster, Some(3)); assert!(limits_for(Tier::Free).analyzer_read_only); }
    #[test] fn key_roundtrip_and_tamper(){ let k=issue_key(Tier::Premium, 4_000_000_000, 2); let info=verify_key(&k, 1_700_000_000).unwrap(); assert_eq!(info.tier, Tier::Premium); let mut bad=k.clone(); bad.replace_range(bad.len()-1.., "0"); if bad==k { bad.replace_range(bad.len()-1.., "1"); } assert!(verify_key(&bad, 1_700_000_000).is_err()); let expired=issue_key(Tier::Premium, 1000, 1); assert_eq!(verify_key(&expired, 2000), Err(LicenseError::Expired)); }
    #[test] fn trial_expired_falls_to_free(){ let p=tmp("trial.json"); let _=std::fs::remove_file(&p); let st=trial_start(&p, 1_000_000).unwrap(); assert_eq!(st.first_run_unix, 1_000_000); assert!(matches!(trial_status(&p, 1_000_000+86400*3), TrialStatus::Active{days_left:11})); assert_eq!(trial_status(&p, 1_000_000+86400*20), TrialStatus::Expired); let lp=tmp("no-license.json"); let _=std::fs::remove_file(&lp); assert_eq!(resolve_effective(&lp,&p,1_000_000+86400*20).tier, Tier::Free); assert_eq!(resolve_effective(&lp,&p,1_000_000+86400).tier, Tier::Trial); let _=std::fs::remove_file(&p); }
}
