//! Drive-letter mounting.
//!
//! * **Pool** → a real merged filesystem: rclone `union` over the member
//!   folders, mounted through WinFsp (Windows) or FUSE (Linux). One drive
//!   letter, one namespace, every file of every member disk.
//! * **Folder / single member disk** → a plain directory mapped to a drive
//!   letter with `subst`/`DefineDosDevice` on Windows, a symlink on Linux.
//!
//! No symlink/junction tree is used to represent a pool any more.

use crate::store;
use crate::{OmniError, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What a mounted drive points at.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub enum MountKind {
    /// A plain folder.
    Folder,
    /// Legacy: a stitched junction view of a pool (no longer created).
    PoolView,
    /// One member disk of a pool.
    MemberDisk,
    /// A real merged filesystem of a pool (rclone union + WinFsp/FUSE).
    MergedPool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MountRecord {
    pub id: String,
    /// Upper case drive letter without colon, e.g. `O`.
    pub letter: String,
    pub label: String,
    pub target: String,
    pub kind: MountKind,
    pub pool_id: Option<String>,
    pub created_unix: u64,
}

fn registry_path() -> PathBuf {
    store::data_dir().join("mounts.json")
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Persisted list of mounts created by the app.
pub fn list_mounts() -> Vec<MountRecord> {
    store::read_json::<Vec<MountRecord>>(&registry_path()).unwrap_or_default()
}

fn save_mounts(list: &[MountRecord]) -> Result<()> {
    store::write_json(&registry_path(), &list)
}

/// Drive letters that are free right now (checked against the OS).
pub fn free_letters() -> Vec<String> {
    let used: Vec<String> = system_letters();
    ('A'..='Z')
        .map(|c| c.to_string())
        .filter(|l| !used.contains(l))
        .collect()
}

/// Drive letters currently used by the operating system.
pub fn system_letters() -> Vec<String> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLogicalDrives() -> u32;
        }
        let mask = unsafe { GetLogicalDrives() };
        let mut out = Vec::new();
        for i in 0..26u32 {
            if mask & (1 << i) != 0 {
                out.push(((b'A' + i as u8) as char).to_string());
            }
        }
        out
    }
    #[cfg(not(windows))]
    {
        // On unix we only track our own mounts; letters are informational.
        Vec::new()
    }
}

/// Validate a drive letter such as `O` or `O:`.
pub fn normalize_letter(letter: &str) -> Result<String> {
    let l = letter.trim().trim_end_matches(':').trim().to_uppercase();
    let mut chars = l.chars();
    let c = chars
        .next()
        .ok_or_else(|| OmniError::Invalid("drive letter is empty".into()))?;
    if chars.next().is_some() || !c.is_ascii_alphabetic() {
        return Err(OmniError::Invalid(format!(
            "'{letter}' is not a single drive letter"
        )));
    }
    Ok(c.to_string())
}

#[cfg(windows)]
fn define_dos_device(letter: &str, target: Option<&str>) -> Result<()> {
    #[link(name = "kernel32")]
    extern "system" {
        fn DefineDosDeviceW(
            dwflags: u32,
            lpcdevicefilename: *const u16,
            lptargetpath: *const u16,
        ) -> i32;
    }
    const DDD_NO_BROADCAST_SYSTEM: u32 = 0x0000_0008;
    const DDD_REMOVE_DEFINITION: u32 = 0x0000_0002;
    const DDD_RAW_TARGET_PATH: u32 = 0x0000_0001;

    let name: Vec<u16> = format!("{letter}:")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // With DDD_RAW_TARGET_PATH the target is a native NT path: "\\??\\C:\\dir".
    let nt_target = target.map(|t| {
        let cleaned = t.trim_start_matches("\\\\?\\").trim_start_matches("\\\\??\\");
        format!("\\\\??\\{cleaned}")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    });
    let target_ptr = match &nt_target {
        Some(v) => v.as_ptr(),
        None => std::ptr::null(),
    };
    let flags = if target.is_some() {
        DDD_NO_BROADCAST_SYSTEM | DDD_RAW_TARGET_PATH
    } else {
        DDD_NO_BROADCAST_SYSTEM | DDD_REMOVE_DEFINITION
    };
    // SAFETY: both strings are NUL terminated; a null target is valid for removal.
    let ok = unsafe { DefineDosDeviceW(flags, name.as_ptr(), target_ptr) };
    if ok == 0 {
        return Err(OmniError::External(format!(
            "DefineDosDevice failed for {letter}: {}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(())
}

#[cfg(windows)]
fn subst_fallback(letter: &str, target: &Path) -> Result<()> {
    let out = std::process::Command::new("subst")
        .arg(format!("{letter}:"))
        .arg(win_path(target))
        .output()
        .map_err(|e| OmniError::External(format!("subst failed: {e}")))?;
    if !out.status.success() {
        return Err(OmniError::External(format!(
            "subst failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(())
}

#[cfg(windows)]
fn subst_remove(letter: &str) -> Result<()> {
    let out = std::process::Command::new("subst")
        .arg(format!("{letter}:"))
        .arg("/D")
        .output()
        .map_err(|e| OmniError::External(format!("subst failed: {e}")))?;
    if !out.status.success() {
        return Err(OmniError::External(format!(
            "subst /D failed: {}",
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(())
}

/// Expose a folder as a drive letter.
pub fn mount_folder(letter: &str, target: &Path, label: &str) -> Result<MountRecord> {
    let letter = normalize_letter(letter)?;
    if !target.is_dir() {
        return Err(OmniError::NotFound(format!(
            "{} is not an existing folder",
            target.display()
        )));
    }
    std::fs::create_dir_all(target)?;

    #[cfg(windows)]
    {
        // `subst` ships with Windows and reliably maps a folder to a drive
        // letter; DefineDosDevice is the fallback for the same job.
        if let Err(subst_err) = subst_fallback(&letter, target) {
            define_dos_device(&letter, Some(&target.to_string_lossy())).map_err(|_| subst_err)?;
        }
    }
    #[cfg(not(windows))]
    {
        let link = unix_link_path(&letter);
        if let Some(parent) = link.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(target, &link)
            .map_err(|e| OmniError::External(format!("symlink failed: {e}")))?;
    }

    let rec = MountRecord {
        id: format!("{}-{}", letter.to_lowercase(), now_unix()),
        letter,
        label: label.to_string(),
        target: target.to_string_lossy().to_string(),
        kind: MountKind::Folder,
        pool_id: None,
        created_unix: now_unix(),
    };
    let mut list = list_mounts();
    list.retain(|m| m.letter != rec.letter);
    list.push(rec.clone());
    save_mounts(&list)?;
    Ok(rec)
}

/// Remove a drive letter mapping created by the app.
pub fn unmount(letter: &str) -> Result<()> {
    let letter = normalize_letter(letter)?;
    let mut list = list_mounts();
    let before = list.len();
    list.retain(|m| m.letter != letter);
    if list.len() == before {
        return Err(OmniError::NotFound(format!(
            "no OmniDrive mount for letter {letter}"
        )));
    }
    save_mounts(&list)?;

    #[cfg(windows)]
    {
        // The mapping may come from subst or from DefineDosDevice — clear both.
        let _ = subst_remove(&letter);
        let _ = define_dos_device(&letter, None);
    }
    #[cfg(not(windows))]
    {
        let link = unix_link_path(&letter);
        let _ = std::fs::remove_file(link);
    }
    Ok(())
}

#[cfg(not(windows))]
fn unix_link_path(letter: &str) -> PathBuf {
    store::data_dir()
        .join("drives")
        .join(format!("{letter}.drive"))
}

/// Windows-style path string (backslashes only).
///
/// cmd built-ins such as `mklink` treat `/` as a switch separator, so a path
/// like `C:/Users/...` would be parsed as the switch `/Users`. The same mix
/// makes rclone read `C:/x` as remote `C:` — always normalise.
#[cfg(windows)]
fn win_path(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\")
}

#[cfg(not(windows))]
fn win_path(p: &Path) -> String {
    p.to_string_lossy().to_string()
}

/// Mount a single member disk of a pool as a drive letter.
pub fn mount_member(pool: &crate::pool::Pool, disk_id: &str, letter: &str) -> Result<MountRecord> {
    let disk = pool
        .disk(disk_id)
        .ok_or_else(|| OmniError::NotFound(format!("disk {disk_id}")))?;
    let rec = mount_folder(letter, &disk.path, &disk.label)?;
    let mut rec = rec;
    rec.kind = MountKind::MemberDisk;
    rec.pool_id = Some(pool.id.clone());
    let mut list = list_mounts();
    if let Some(slot) = list.iter_mut().find(|m| m.letter == rec.letter) {
        *slot = rec.clone();
    }
    save_mounts(&list)?;
    Ok(rec)
}

/// Name of the rclone remote that merges a pool's member folders.
pub fn merged_remote_name(pool_id: &str) -> String {
    format!("omni-{}", pool_id)
}

/// Pool folders of the member disks that are reachable right now.
///
/// A missing upstream breaks the whole union, so offline disks are skipped.
fn merged_upstreams(pool: &crate::pool::Pool) -> Result<Vec<PathBuf>> {
    let online: Vec<&crate::pool::PoolDisk> =
        pool.disks.iter().filter(|d| pool.is_online(&d.id)).collect();
    if online.is_empty() {
        return Err(OmniError::NotFound(
            "no member disk of the pool is reachable".into(),
        ));
    }
    Ok(online.iter().map(|d| pool.pool_root(d)).collect())
}

/// Source for `rclone mount`: a union remote for multi-disk pools, the pool
/// folder itself for single-disk pools.
pub fn ensure_merged_remote(pool: &crate::pool::Pool) -> Result<String> {
    let roots = merged_upstreams(pool)?;
    // rclone refuses an upstream that does not exist, so every reachable disk
    // must have its pool folder
    for r in &roots {
        std::fs::create_dir_all(r)?;
    }
    if roots.len() == 1 {
        // no remote needed — mounting the folder directly avoids rclone's
        // "local" remote defaulting to the current working directory
        return Ok(roots[0].to_string_lossy().to_string());
    }

    let (bin, env) = crate::tools::rclone_command()
        .ok_or_else(|| OmniError::External("rclone tidak ditemukan di dalam aplikasi".into()))?;
    let name = merged_remote_name(&pool.id);
    let upstreams = roots
        .iter()
        .map(|r| win_path(r))
        .collect::<Vec<_>>()
        .join(" ");

    let run = |args: &[&str]| -> Result<String> {
        let mut cmd = std::process::Command::new(&bin);
        cmd.args(args).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        for (k, v) in &env {
            cmd.env(k, v);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd.output().map_err(|e| OmniError::External(e.to_string()))?;
        if !out.status.success() {
            return Err(OmniError::External(format!(
                "rclone {} gagal: {}",
                args.first().unwrap_or(&""),
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    };

    // delete first: `config create` refuses to overwrite an existing remote
    let _ = run(&["config", "delete", &name]);
    // `union` merges the namespaces of all member folders (combine would nest
    // them per upstream instead of merging).
    run(&["config", "create", &name, "union", "upstreams", &upstreams])?;
    Ok(name)
}

/// Mount a pool as a **real merged filesystem** (one drive letter, all files
/// from all member disks) using rclone's `combine` backend.
///
/// Needs WinFsp on Windows (installed once) or FUSE on Linux.
pub fn mount_merged(pool: &crate::pool::Pool, letter: &str) -> Result<MountRecord> {
    let (bin, env) = crate::tools::rclone_command()
        .ok_or_else(|| OmniError::External("rclone tidak ditemukan di dalam aplikasi".into()))?;
    let letter = normalize_letter(letter)?;
    let mount_point = format!("{letter}:");
    let volname = pool.name.clone();

    // a running mount holds a snapshot of the old disk set -> stop it first;
    // when the mount below fails nothing may be left running
    stop_mount_process(&letter);
    // Windows keeps the letter busy for a moment after the process is gone
    wait_for_free_letter(&letter, 10);

    let source = ensure_merged_remote(pool)?;
    // a union remote is a name ("omni-my-pool"), a single-disk pool is a folder
    // path — only the former needs the trailing ":" for rclone
    let remote = if pool.online_disks().len() > 1 {
        format!("{source}:")
    } else {
        source.clone()
    };
    let port = free_port()?;
    let mut cmd = std::process::Command::new(&bin);
    cmd.args([
        "serve",
        "webdav",
        &remote,
        "--addr",
        &format!("127.0.0.1:{port}"),
        // writes go straight to the pool folders (no VFS cache in between)
        "--vfs-cache-mode",
        "off",
    ]);
    // the server runs in the background: it must not hold our stdout/stderr open
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    for (k, v) in &env {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| OmniError::External(format!("gagal menjalankan rclone serve: {e}")))?;

    // wait for the WebDAV server to answer, then map it to the drive letter
    let url = format!("http://127.0.0.1:{port}/");
    wait_for_http(&url, 15);
    map_network_drive(&letter, &url)?;

    let rec = MountRecord {
        id: format!("merged-{letter}-{}", now_unix()),
        letter,
        label: pool.name.clone(),
        target: url,
        kind: MountKind::MergedPool,
        pool_id: Some(pool.id.clone()),
        created_unix: now_unix(),
    };
    let mut list = list_mounts();
    list.retain(|m| m.letter != rec.letter);
    list.push(rec.clone());
    if let Err(e) = save_mounts(&list) {
        let _ = child.kill(); // no stale rclone process left behind
        return Err(e);
    }
    // keep the pid so the app can stop the mount later
    let mut pids = store::read_json::<BTreeMap<String, u32>>(&store::data_dir().join("mount-pids.json"))
        .unwrap_or_default();
    pids.insert(rec.letter.clone(), child.id());
    let _ = store::write_json(&store::data_dir().join("mount-pids.json"), &pids);
    Ok(rec)
}

/// Wait until the drive letter is free again (Windows releases it a moment
/// after the mount process is gone).
fn wait_for_free_letter(letter: &str, timeout_secs: u64) {
    let letter = letter.to_uppercase();
    for _ in 0..(timeout_secs * 10) {
        if !system_letters().iter().any(|l| l == &letter) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// Stop the rclone mount process behind a drive letter (if any).
fn stop_mount_process(letter: &str) {
    let letter = letter.to_uppercase();
    let mut pids = store::read_json::<BTreeMap<String, u32>>(&store::data_dir().join("mount-pids.json"))
        .unwrap_or_default();
    if let Some(pid) = pids.remove(&letter) {
        kill_pid(pid);
        let _ = store::write_json(&store::data_dir().join("mount-pids.json"), &pids);
    }
    // the merged drive is a WebDAV mapping: drop it, otherwise the letter
    // stays taken ("local device name is already in use")
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("net")
            .args(["use", &format!("{letter}:"), "/delete", "/y"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output();
    }
    // the pid file can be stale (e.g. a mount started by another tool), so
    // also kill any rclone that still mounts this letter
    #[cfg(windows)]
    {
        let script = format!(
            "Get-CimInstance Win32_Process -Filter \"Name='rclone.exe'\" | \
             Where-Object {{ $_.CommandLine -match 'mount .* {letter}:' }} | \
             ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }}",
            letter = letter
        );
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

fn kill_pid(pid: u32) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill").arg(pid.to_string()).output();
    }
}

/// Restart the merged mount of a pool (call after the disk set changes).
///
/// This is the StableBit-style hot swap: the drive letter stays registered,
/// the filesystem is restarted with the new upstreams, no user action needed.
pub fn remount_merged(pool_id: &str) -> Result<bool> {
    let Some(rec) = list_mounts().into_iter().find(|m| {
        m.kind == MountKind::MergedPool && m.pool_id.as_deref() == Some(pool_id)
    }) else {
        return Ok(false); // pool is not mounted as a merged fs
    };
    let Some(pool) = crate::pool::store::PoolStore::new().get(pool_id) else {
        return Ok(false);
    };
    mount_merged(&pool, &rec.letter)?;
    Ok(true)
}

/// Stop a merged mount started by [`mount_merged`].
pub fn unmount_merged(letter: &str) -> Result<()> {
    let letter = normalize_letter(letter)?;
    stop_mount_process(&letter);
    // the drive is a WebDAV mapping, not a subst/DefineDosDevice
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("net")
            .args(["use", &format!("{letter}:"), "/delete", "/y"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("fusermount").arg("-u").arg(&letter).output();
    }
    wait_for_free_letter(&letter, 5);
    Ok(())
}

/// Free TCP port on loopback (for the rclone WebDAV server).
fn free_port() -> Result<u16> {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .map(|l| l.local_addr().map(|a| a.port()).unwrap_or(8099))
        .map_err(|e| OmniError::External(e.to_string()))
}

/// Poll the WebDAV server until it answers (up to `timeout_secs`).
fn wait_for_http(url: &str, timeout_secs: u64) -> bool {
    let client = std::net::TcpStream::connect_timeout(
        &format!("127.0.0.1:{}", url.rsplit(':').next().unwrap_or("80")).parse().unwrap_or_else(|_| "127.0.0.1:80".parse().unwrap()),
        std::time::Duration::from_secs(1),
    );
    if client.is_ok() {
        return true;
    }
    for _ in 0..(timeout_secs * 2) {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if std::net::TcpStream::connect_timeout(
            &format!("127.0.0.1:{}", url.rsplit(':').next().unwrap_or("80")).parse().unwrap_or_else(|_| "127.0.0.1:80".parse().unwrap()),
            std::time::Duration::from_secs(1),
        )
        .is_ok()
        {
            return true;
        }
    }
    false
}

/// Map `url` to `letter` as a Windows drive letter (WebDAV).
fn map_network_drive(letter: &str, url: &str) -> Result<()> {
    #[cfg(windows)]
    {
        let out = std::process::Command::new("net")
            .args(["use", &format!("{letter}:"), url, "/persistent:no"])
            .output()
            .map_err(|e| OmniError::External(format!("net use gagal: {e}")))?;
        if !out.status.success() {
            return Err(OmniError::External(format!(
                "net use {} gagal: {}",
                letter,
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (letter, url);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letter_normalisation() {
        assert_eq!(normalize_letter("o").unwrap(), "O");
        assert_eq!(normalize_letter("O:").unwrap(), "O");
        assert!(normalize_letter("").is_err());
        assert!(normalize_letter("AB").is_err());
        assert!(normalize_letter("1").is_err());
    }

    #[test]
    fn free_letters_exclude_system_drives() {
        let free = free_letters();
        assert!(!free.is_empty());
        #[cfg(windows)]
        {
            assert!(!free.contains(&"C".to_string()));
        }
    }

    #[test]
    fn merged_source_skips_offline_disk() {
        let base = std::env::temp_dir().join(format!("omni-merged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let mut pool = crate::pool::Pool::new("merged");
        pool.add_disk("d1", "D1", base.join("d1")).unwrap();
        pool.add_disk("d2", "D2", base.join("d2")).unwrap();
        pool.add_disk("d3", "D3", base.join("d3")).unwrap();
        let root1 = pool.pool_root(pool.disk("d1").unwrap());
        let root2 = pool.pool_root(pool.disk("d2").unwrap());
        // d3 is pulled out of the machine
        std::fs::remove_dir_all(base.join("d3")).unwrap();

        // the union only gets the reachable disks
        let roots = merged_upstreams(&pool).unwrap();
        assert_eq!(roots, vec![root1.clone(), root2.clone()]);

        // one disk left -> its pool folder is mounted directly
        std::fs::remove_dir_all(base.join("d2")).unwrap();
        let src = ensure_merged_remote(&pool).unwrap();
        assert_eq!(src, root1.to_string_lossy().to_string());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn merged_source_errors_when_no_disk_is_reachable() {
        let base = std::env::temp_dir().join(format!("omni-merged-off-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let mut pool = crate::pool::Pool::new("merged-off");
        pool.add_disk("d1", "D1", base.join("d1")).unwrap();
        pool.add_disk("d2", "D2", base.join("d2")).unwrap();
        std::fs::remove_dir_all(base.join("d1")).unwrap();
        std::fs::remove_dir_all(base.join("d2")).unwrap();

        let err = ensure_merged_remote(&pool).unwrap_err();
        assert!(err.to_string().contains("reachable"), "{err}");

        let _ = std::fs::remove_dir_all(&base);
    }
}
