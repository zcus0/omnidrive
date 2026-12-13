//! An end-to-end mount test: mount a real backend, then use it through the
//! kernel filesystem API exactly as a program would.
//!
//! Skipped when the machine cannot mount (no /dev/fuse, containers), so the suite
//! stays green everywhere while proving the real path where it can.

#![cfg(unix)]

use omni_core::job::Cancel;
use omni_mount::mount_manager_for_test;
use omni_vfs::{MemoryProvider, Vfs};
use std::io::Cursor;
use std::sync::Arc;

fn can_mount() -> bool {
    omni_mount::availability().available
}

/// The mount point is cleaned up even if the test panics.
struct Fixture {
    dir: std::path::PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fixture(tag: &str) -> Fixture {
    let dir = std::env::temp_dir().join(format!("omni-e2e-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Fixture { dir }
}

#[test]
fn a_mounted_backend_behaves_like_a_directory() {
    if !can_mount() {
        eprintln!("skipping: this machine cannot mount filesystems");
        return;
    }
    let f = fixture("rw");
    let backend = Arc::new(MemoryProvider::new("mem"));
    let mut src = Cursor::new(b"from the backend".to_vec());
    backend
        .write("hello.txt", &mut src, 16, &Cancel::new())
        .unwrap();
    backend.create_dir("docs").unwrap();

    let mgr = mount_manager_for_test(f.dir.join("mounts.json"));
    let record = omni_mount::MountRecord {
        id: "t1".into(),
        backend: "mem".into(),
        backend_name: "Memory".into(),
        remote_path: String::new(),
        mountpoint: f.dir.join("mnt"),
        read_only: false,
        cache_bytes: 1024 * 1024,
        persist: false,
        created_unix: 0,
        kind: None,
    };
    mgr.mount(record, backend.clone() as Arc<dyn Vfs>, false)
        .expect("mount should succeed");

    // Read a file that lives in the backend.
    let got = std::fs::read_to_string(f.dir.join("mnt/hello.txt")).expect("read through the mount");
    assert_eq!(got, "from the backend");

    // List the directory.
    let names: Vec<String> = std::fs::read_dir(f.dir.join("mnt"))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert!(names.contains(&"hello.txt".to_string()), "{names:?}");
    assert!(names.contains(&"docs".to_string()), "{names:?}");

    // Write a new file through the mount and confirm it lands in the backend.
    let payload = b"written through fuse";
    std::fs::write(f.dir.join("mnt/new.txt"), payload).unwrap();
    let meta = backend.stat("new.txt").expect("file should exist in the backend");
    assert_eq!(meta.size, payload.len() as u64);

    // Create a directory through the mount.
    std::fs::create_dir(f.dir.join("mnt/made-here")).unwrap();
    assert!(backend.stat("made-here").is_ok());

    // Delete through the mount.
    std::fs::remove_file(f.dir.join("mnt/new.txt")).unwrap();
    assert!(backend.stat("new.txt").is_err());

    mgr.unmount_all();
}

#[test]
fn a_read_only_mount_refuses_writes() {
    if !can_mount() {
        return;
    }
    let f = fixture("ro");
    let backend = Arc::new(MemoryProvider::new("mem"));
    let mut src = Cursor::new(b"content".to_vec());
    backend.write("a.txt", &mut src, 7, &Cancel::new()).unwrap();

    let mgr = mount_manager_for_test(f.dir.join("mounts.json"));
    let record = omni_mount::MountRecord {
        id: "t2".into(),
        backend: "mem".into(),
        backend_name: "Memory".into(),
        remote_path: String::new(),
        mountpoint: f.dir.join("mnt"),
        read_only: true,
        cache_bytes: 1024,
        persist: false,
        created_unix: 0,
        kind: None,
    };
    mgr.mount(record, backend.clone() as Arc<dyn Vfs>, false).unwrap();
    assert!(std::fs::read_to_string(f.dir.join("mnt/a.txt")).is_ok());
    let write = std::fs::write(f.dir.join("mnt/b.txt"), b"nope");
    assert!(write.is_err(), "a read-only mount must refuse writes");
    mgr.unmount_all();
}
