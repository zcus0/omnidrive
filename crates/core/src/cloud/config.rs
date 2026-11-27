//! Built-in cloud account configuration.
//!
//! The app talks to the bundled rclone directly — no terminal window:
//! * `providers()`      → daftar provider + skema field (dari `rclone config providers`)
//! * `create_remote()`  → `rclone config create` (non-interaktif)
//! * `authorize_*()`    → alur OAuth via browser lokal (`rclone authorize`),
//!   URL ditampilkan di aplikasi dan token ditangkap otomatis.

use crate::tools;
use crate::{OmniError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

fn rclone() -> Result<(std::path::PathBuf, Vec<(String, String)>)> {
    tools::rclone_command()
        .ok_or_else(|| OmniError::External("rclone tidak ditemukan di dalam aplikasi".into()))
}

fn run_rclone(args: &[&str]) -> Result<String> {
    let (bin, env) = rclone()?;
    let mut cmd = Command::new(bin);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::null());
    for (k, v) in env {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd
        .output()
        .map_err(|e| OmniError::External(format!("rclone gagal dijalankan: {e}")))?;
    if !out.status.success() {
        return Err(OmniError::External(format!(
            "rclone {}: gagal",
            args.first().unwrap_or(&"")
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

// ---------------------------------------------------------------- providers

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderOption {
    pub name: String,
    #[serde(rename = "help")]
    pub help: String,
    #[serde(rename = "default")]
    pub default: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub required: bool,
    pub advanced: bool,
    pub is_password: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderInfo {
    pub name: String,
    pub description: String,
    /// true bila provider memakai OAuth (login via browser)
    pub oauth: bool,
    pub options: Vec<ProviderOption>,
}

#[derive(Debug, Deserialize)]
struct RawProvider {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Description")]
    description: String,
    #[serde(rename = "Options")]
    options: Vec<RawOption>,
}

#[derive(Debug, Deserialize)]
struct RawOption {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Help")]
    help: String,
    #[serde(rename = "DefaultStr")]
    default_str: String,
    #[serde(rename = "Type")]
    kind: String,
    #[serde(rename = "Required")]
    required: bool,
    #[serde(rename = "Advanced")]
    advanced: bool,
    #[serde(rename = "IsPassword")]
    is_password: bool,
}

/// Daftar provider yang didukung rclone beserta field konfigurasinya.
pub fn providers() -> Result<Vec<ProviderInfo>> {
    let text = run_rclone(&["config", "providers"])?;
    let raw: Vec<RawProvider> =
        serde_json::from_str(&text).map_err(|e| OmniError::Invalid(e.to_string()))?;
    Ok(raw
        .into_iter()
        .filter(|p| !p.name.is_empty())
        .map(|p| {
            let oauth = p.options.iter().any(|o| o.name == "token");
            ProviderInfo {
                name: p.name,
                description: p.description,
                oauth,
                options: p
                    .options
                    .into_iter()
                    .map(|o| ProviderOption {
                        name: o.name,
                        help: o.help,
                        default: o.default_str,
                        kind: o.kind,
                        required: o.required,
                        advanced: o.advanced,
                        is_password: o.is_password,
                    })
                    .collect(),
            }
        })
        .collect())
}

/// Buat remote baru di konfigurasi aplikasi (tanpa interaksi terminal).
pub fn create_remote(
    name: &str,
    provider: &str,
    params: &BTreeMap<String, String>,
) -> Result<()> {
    if name.trim().is_empty() || provider.trim().is_empty() {
        return Err(OmniError::Invalid("nama remote dan provider wajib diisi".into()));
    }
    if name.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
        return Err(OmniError::Invalid(
            "nama remote hanya boleh huruf, angka, '-' dan '_'".into(),
        ));
    }
    let mut args: Vec<String> = vec![
        "config".into(),
        "create".into(),
        "--non-interactive".into(),
        name.into(),
        provider.into(),
    ];
    for (k, v) in params {
        if k.trim().is_empty() || v.trim().is_empty() {
            continue;
        }
        args.push(format!("{k}={v}"));
    }
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_rclone(&refs)?;
    Ok(())
}

// ----------------------------------------------------------- OAuth authorize

#[derive(Debug, Clone, Default, Serialize)]
pub struct AuthStatus {
    pub provider: String,
    /// URL yang harus dibuka pengguna (bila browser tidak terbuka sendiri).
    pub url: Option<String>,
    /// Token JSON yang diterima setelah login sukses.
    pub token: Option<String>,
    pub done: bool,
    pub error: Option<String>,
}

#[derive(Default)]
struct Registry {
    tasks: BTreeMap<String, Arc<Mutex<AuthStatus>>>,
}

fn registry() -> &'static Mutex<Registry> {
    static REG: OnceLock<Mutex<Registry>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(Registry::default()))
}

fn child_process_ext(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
        let _ = cmd;
    }
}

/// Mulai alur OAuth di latar belakang; pengguna cukup login di browser.
pub fn authorize_start(provider: &str) -> Result<String> {
    let (bin, env) = rclone()?;
    let mut cmd = Command::new(bin);
    cmd.arg("authorize")
        .arg(provider)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in env {
        cmd.env(k, v);
    }
    child_process_ext(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| OmniError::External(format!("gagal menjalankan rclone authorize: {e}")))?;
    let stdout = child.stdout.take().expect("stdout piped");
    let stderr = child.stderr.take().expect("stderr piped");

    let id = format!("auth-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0));
    let status = Arc::new(Mutex::new(AuthStatus {
        provider: provider.to_string(),
        ..Default::default()
    }));

    // stdout: token JSON setelah proses login sukses
    {
        let status = Arc::clone(&status);
        thread::spawn(move || {
            use std::io::BufRead;
            let reader = std::io::BufReader::new(stdout);
            let mut in_token = false;
            let mut token = String::new();
            for line in reader.lines().map_while(|l| l.ok()) {
                let line = line.trim().to_string();
                if line.starts_with("Paste the following") {
                    in_token = true;
                    continue;
                }
                if line.starts_with("<---End paste") {
                    in_token = false;
                    if !token.is_empty() {
                        if let Ok(mut s) = status.lock() {
                            s.token = Some(token.trim().to_string());
                        }
                    }
                    continue;
                }
                if in_token {
                    token.push_str(&line);
                } else if line.starts_with('{') {
                    // beberapa versi langsung mencetak token tanpa header
                    if let Ok(mut s) = status.lock() {
                        s.token = Some(line);
                    }
                }
            }
            if let Ok(mut s) = status.lock() {
                s.done = true;
            }
        });
    }

    // stderr: URL login (NOTICE)
    {
        let status = Arc::clone(&status);
        thread::spawn(move || {
            use std::io::BufRead;
            let reader = std::io::BufReader::new(stderr);
            for line in reader.lines().map_while(|l| l.ok()) {
                if let Some(pos) = line.find("following link:") {
                    let url = line[pos + "following link:".len()..].trim().to_string();
                    if let Ok(mut s) = status.lock() {
                        s.url = Some(url);
                    }
                }
            }
        });
    }

    // watchdog: tandai selesai saat proses keluar
    {
        let status = Arc::clone(&status);
        let pid = child.id();
        thread::spawn(move || {
            let _ = child.wait();
            let _ = pid;
            if let Ok(mut s) = status.lock() {
                s.done = true;
            }
        });
    }

    registry()
        .lock()
        .map_err(|_| OmniError::Invalid("registry terkunci".into()))?
        .tasks
        .insert(id.clone(), status);
    Ok(id)
}

/// Status alur OAuth yang sedang berjalan.
pub fn authorize_status(id: &str) -> Option<AuthStatus> {
    let reg = registry().lock().ok()?;
    let status = reg.tasks.get(id)?;
    let snapshot = status.lock().ok()?.clone();
    Some(snapshot)
}

/// Batalkan alur OAuth.
pub fn authorize_cancel(id: &str) -> bool {
    let Ok(reg) = registry().lock() else {
        return false;
    };
    let Some(status) = reg.tasks.get(id) else {
        return false;
    };
    let mut done = false;
    if let Ok(mut s) = status.lock() {
        s.done = true;
        s.error = Some("dibatalkan".into());
        done = true;
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_list_is_available_when_rclone_is_bundled() {
        if !tools::rclone_available() {
            return; // CI tanpa bundel rclone
        }
        let list = providers().expect("providers");
        assert!(list.len() > 30, "expected many providers, got {}", list.len());
        let drive = list.iter().find(|p| p.name == "drive");
        assert!(drive.is_some(), "drive provider ada");
        let drive = drive.unwrap();
        assert!(drive.oauth, "drive memakai OAuth");
        assert!(drive.options.iter().any(|o| o.name == "client_id"));
        let s3 = list.iter().find(|p| p.name == "s3").unwrap();
        assert!(!s3.oauth, "s3 bukan OAuth");
        assert!(s3.options.iter().any(|o| o.name == "access_key_id"));
    }

    #[test]
    fn create_remote_validates_name() {
        let mut params = BTreeMap::new();
        params.insert("remote".to_string(), "/tmp".to_string());
        assert!(create_remote("", "alias", &params).is_err());
        assert!(create_remote("bad name!", "alias", &params).is_err());
    }
}
