//! Drive-letter mounting that needs **no third party install**.
//!
//! * Windows — a folder is exposed as a drive letter with `DefineDosDevice`
//!   (the same mechanism `subst` uses, shipped with Windows) and a pool view
//!   is stitched with directory junctions (`mklink /J`, no admin rights).
//! * Linux/macOS — a symlink in `~/OmniDrive` (and `mount --bind` is used
//!   when the app may run privileged).
//!
//! A real merged filesystem for multi-disk pools would need a kernel driver
//! (WinFsp/FUSE); that is intentionally out of scope. What works today:
//! member drives, junction views and the app's own merged Explorer.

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
    /// A stitched view of a pool (junctions / symlinks).
    PoolView,
    /// One member disk of a pool.
    MemberDisk,
    /// A real merged filesystem of a pool (rclone combine + WinFsp/FUSE).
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

/// Where the stitched view of a pool lives.
pub fn pool_view_root(pool_id: &str) -> PathBuf {
    store::data_dir()
        .join("views")
        .join(pool_id)
}

/// Build a merged view of a pool without any driver:
///
/// * every top level folder of the pool is exposed through a junction (Windows)
///   or symlink (unix) pointing at the disk that holds most of its files;
/// * single files are linked from the disk that holds them.
///
/// The result is a normal folder you can mount as a drive letter.
pub fn build_pool_view(pool: &crate::pool::Pool) -> Result<PathBuf> {
    let view = pool_view_root(&pool.id);
    if view.exists() {
        let _ = std::fs::remove_dir_all(&view);
    }
    std::fs::create_dir_all(&view)?;
    let index = pool.file_index();
    merge_level(pool, &index, "", &view)?;
    Ok(view)
}

/// Merge one directory level of a pool into `out`.
///
/// A folder that lives on a single disk becomes a junction; a folder spread
/// over several disks becomes a real directory whose children are merged
/// recursively — otherwise the files on the other disks would be invisible in
/// the mounted view.
fn merge_level(
    pool: &crate::pool::Pool,
    index: &BTreeMap<String, crate::pool::PoolFile>,
    prefix: &str,
    out: &Path,
) -> Result<()> {
    let pfx = if prefix.is_empty() {
        String::new()
    } else {
        format!("{prefix}/")
    };

    // files that sit directly in this level
    for (path, file) in index.iter() {
        let Some(rest) = path.strip_prefix(&pfx) else {
            continue;
        };
        if rest.contains('/') {
            continue;
        }
        // prefer a copy on the same volume as the view: hard links then work
        let source = file
            .copies
            .iter()
            .filter_map(|id| pool.disk(id))
            .map(|d| pool.file_path(d, path))
            .find(|p| same_volume(p, out))
            .or_else(|| {
                file.copies
                    .iter()
                    .filter_map(|id| pool.disk(id))
                    .map(|d| pool.file_path(d, path))
                    .next()
            });
        let Some(source) = source else { continue };
        if source.is_file() {
            link_file(&source, &out.join(rest))?;
        }
    }

    // sub folders of this level, with the bytes each disk holds below them
    let mut dirs: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    for (path, file) in index.iter() {
        let Some(rest) = path.strip_prefix(&pfx) else {
            continue;
        };
        let Some((child, _)) = rest.split_once('/') else {
            continue;
        };
        for copy in &file.copies {
            *dirs
                .entry(child.to_string())
                .or_default()
                .entry(copy.clone())
                .or_default() += file.size;
        }
    }

    for (child, per_disk) in dirs {
        let link = out.join(&child);
        if per_disk.len() == 1 {
            // folder lives on one disk only -> junction, zero copy
            let Some((disk_id, _)) = per_disk.into_iter().next() else {
                continue;
            };
            let Some(disk) = pool.disk(&disk_id) else {
                continue;
            };
            let source = pool.pool_root(disk).join(&child);
            if source.is_dir() {
                link_dir(&source, &link)?;
            }
        } else {
            // spread over several disks -> merge level by level
            std::fs::create_dir_all(&link)?;
            let next_prefix = if prefix.is_empty() {
                child.clone()
            } else {
                format!("{prefix}/{child}")
            };
            merge_level(pool, index, &next_prefix, &link)?;
        }
    }
    Ok(())
}

/// Volume (drive letter) a path lives on — used to decide whether a hard link
/// is possible.
fn same_volume(a: &Path, b: &Path) -> bool {
    fn volume(p: &Path) -> String {
        let s = p.to_string_lossy().trim_start_matches(r"\\?\").to_string();
        if s.len() >= 2 && s.as_bytes()[1] == b':' {
            s[..2].to_uppercase()
        } else {
            s.split(['\\', '/']).next().unwrap_or("").to_string()
        }
    }
    volume(a) == volume(b)
}

/// Windows-style path string (backslashes only).
///
/// cmd built-ins such as `mklink` treat `/` as a switch separator, so a path
/// like `C:/Users/...` would be parsed as the switch `/Users`. Always normalise
/// before handing a path to cmd.
#[cfg(windows)]
fn win_path(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\")
}

#[cfg(windows)]
fn link_dir(source: &Path, link: &Path) -> Result<()> {
    // Junctions work without administrator rights, symlinks do not.
    let (s, l) = (win_path(source), win_path(link));
    if s.contains('"') || l.contains('"') {
        return Err(OmniError::Invalid(
            "path must not contain quote characters".into(),
        ));
    }
    let out = std::process::Command::new("cmd")
        // `mklink` is a cmd builtin: pass the arguments separately so the
        // Windows command line quoting keeps paths with spaces intact.
        .args(["/C", "mklink", "/J"])
        .arg(&l)
        .arg(&s)
        .output()
        .map_err(|e| OmniError::External(format!("mklink failed: {e}")))?;
    if !out.status.success() {
        return Err(OmniError::External(format!(
            "mklink /J failed for link '{l}' -> '{s}': {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

#[cfg(not(windows))]
fn link_dir(source: &Path, link: &Path) -> Result<()> {
    std::os::unix::fs::symlink(source, link)
        .map_err(|e| OmniError::External(format!("symlink failed: {e}")))
}

#[cfg(windows)]
fn link_file(source: &Path, link: &Path) -> Result<()> {
    // Hard links only work on the same volume; fall back to a copy.
    if std::fs::hard_link(source, link).is_ok() {
        return Ok(());
    }
    std::fs::copy(source, link)?;
    Ok(())
}

#[cfg(not(windows))]
fn link_file(source: &Path, link: &Path) -> Result<()> {
    std::os::unix::fs::symlink(source, link)
        .map_err(|e| OmniError::External(format!("symlink failed: {e}")))
}

/// Mount a pool as a drive letter (builds the stitched view first).
pub fn mount_pool(pool: &crate::pool::Pool, letter: &str) -> Result<MountRecord> {
    let view = build_pool_view(pool)?;
    let rec = mount_folder(letter, &view, &pool.name)?;
    let mut rec = rec;
    rec.kind = MountKind::PoolView;
    rec.pool_id = Some(pool.id.clone());
    let mut list = list_mounts();
    if let Some(slot) = list.iter_mut().find(|m| m.letter == rec.letter) {
        *slot = rec.clone();
    }
    save_mounts(&list)?;
    Ok(rec)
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

/// Source for `rclone mount`: a union remote for multi-disk pools, the pool
/// folder itself for single-disk pools.
pub fn ensure_merged_remote(pool: &crate::pool::Pool) -> Result<String> {
    let (bin, env) = crate::tools::rclone_command()
        .ok_or_else(|| OmniError::External("rclone tidak ditemukan di dalam aplikasi".into()))?;
    let name = merged_remote_name(&pool.id);
    let upstreams = pool
        .disks
        .iter()
        .map(|d| pool.pool_root(d).to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join(" ");
    if upstreams.is_empty() {
        return Err(OmniError::Invalid("pool tidak punya disk".into()));
    }
    if pool.disks.len() == 1 {
        // no remote needed — mounting the folder directly avoids rclone's
        // "local" remote defaulting to the current working directory
        return Ok(pool.pool_root(&pool.disks[0]).to_string_lossy().to_string());
    }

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
    if pool.disks.len() == 1 {
        // union needs at least two upstreams; a single-disk pool is mounted
        // directly from its folder
        return Ok(pool.pool_root(&pool.disks[0]).to_string_lossy().to_string());
    }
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
    let source = ensure_merged_remote(pool)?;
    let mount_point = format!("{letter}:");
    let volname = pool.name.clone();

    // a running mount holds a snapshot of the old disk set -> stop it first
    stop_mount_process(&letter);

    let mut cmd = std::process::Command::new(&bin);
    cmd.args([
        "mount",
        &source,
        &mount_point,
        // writes go straight to the pool folders (no VFS cache in between)
        "--vfs-cache-mode",
        "off",
        "--volname",
        &volname,
    ]);
    for (k, v) in &env {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let child = cmd
        .spawn()
        .map_err(|e| OmniError::External(format!("gagal menjalankan rclone mount: {e}")))?;

    let rec = MountRecord {
        id: format!("merged-{letter}-{}", now_unix()),
        letter,
        label: pool.name.clone(),
        target: format!("rclone:{source}"),
        kind: MountKind::MergedPool,
        pool_id: Some(pool.id.clone()),
        created_unix: now_unix(),
    };
    let mut list = list_mounts();
    list.retain(|m| m.letter != rec.letter);
    list.push(rec.clone());
    save_mounts(&list)?;
    // keep the pid so the app can stop the mount later
    let mut pids = store::read_json::<BTreeMap<String, u32>>(&store::data_dir().join("mount-pids.json"))
        .unwrap_or_default();
    pids.insert(rec.letter.clone(), child.id());
    let _ = store::write_json(&store::data_dir().join("mount-pids.json"), &pids);
    Ok(rec)
}

/// Stop the rclone mount process behind a drive letter (if any).
fn stop_mount_process(letter: &str) {
    let letter = letter.to_uppercase();
    let mut pids = store::read_json::<BTreeMap<String, u32>>(&store::data_dir().join("mount-pids.json"))
        .unwrap_or_default();
    if let Some(pid) = pids.remove(&letter) {
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/F"])
                .output();
        }
        #[cfg(not(windows))]
        {
            let _ = std::process::Command::new("kill").arg(pid.to_string()).output();
        }
        let _ = store::write_json(&store::data_dir().join("mount-pids.json"), &pids);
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
    unmount(&letter)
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

    #[cfg(windows)]
    #[test]
    fn merged_view_shows_files_spread_over_disks() {
        use crate::pool::Pool;
        let base = std::env::temp_dir().join(format!("omni-view-split-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let mut pool = Pool::new("split");
        pool.add_disk("d1", "D1", base.join("d1")).unwrap();
        pool.add_disk("d2", "D2", base.join("d2")).unwrap();
        pool.duplication = 1;

        // "docs/a.txt" only on d1, "docs/b.txt" only on d2 -> the folder is split
        pool.import_bytes("docs/a.txt", b"A").unwrap();
        let d2 = pool.disk("d2").unwrap().clone();
        let b_path = pool.file_path(&d2, "docs/b.txt");
        std::fs::create_dir_all(b_path.parent().unwrap()).unwrap();
        std::fs::write(&b_path, b"B").unwrap();

        let view = build_pool_view(&pool).expect("view builds");
        let docs = view.join("docs");
        assert!(docs.join("a.txt").is_file(), "a.txt visible in the merged view");
        assert!(docs.join("b.txt").is_file(), "b.txt visible in the merged view");
        assert_eq!(std::fs::read(docs.join("a.txt")).unwrap(), b"A");
        assert_eq!(std::fs::read(docs.join("b.txt")).unwrap(), b"B");
        let _ = std::fs::remove_dir_all(&base);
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

    #[cfg(windows)]
    #[test]
    fn pool_view_is_built_with_junctions() {
        use crate::pool::Pool;
        let base = std::env::temp_dir().join(format!("omni-view-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let mut pool = Pool::new("view-test");
        pool.add_disk("d1", "D1", base.join("d1")).unwrap();
        pool.add_disk("d2", "D2", base.join("d2")).unwrap();
        pool.duplication = 2;
        pool.import_bytes("docs/a.txt", b"content").unwrap();

        let view = build_pool_view(&pool).expect("pool view builds");
        assert!(view.is_dir(), "view dir exists");
        let through_view = view.join("docs").join("a.txt");
        assert!(
            through_view.is_file(),
            "file visible through the view (junction) — view listing: {:?}",
            std::fs::read_dir(&view)
                .map(|d| d.filter_map(|e| e.ok()).map(|e| e.file_name()).collect::<Vec<_>>())
        );
        assert_eq!(std::fs::read(&through_view).unwrap(), b"content");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(windows)]
    #[test]
    fn pool_view_handles_forward_slash_paths() {
        use crate::pool::Pool;
        let base = std::env::temp_dir().join(format!("omni-view-slash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let mut pool = Pool::new("slash-test");
        // Users (and the CLI) type paths with forward slashes: cmd built-ins
        // would read "/Users" as a switch, so the paths must be normalised.
        let disk_path = base.join("d1").to_string_lossy().replace('\\', "/");
        pool.add_disk("d1", "D1", disk_path).unwrap();
        pool.duplication = 1;
        pool.import_bytes("docs/a.txt", b"content").unwrap();

        let view = build_pool_view(&pool).expect("pool view builds with slashed paths");
        assert_eq!(
            std::fs::read(view.join("docs").join("a.txt")).unwrap(),
            b"content"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
