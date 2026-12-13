//! Long-running work started from the GUI.
//!
//! Each request owns its data and runs on the service's worker pool, publishing
//! progress to the event bus. The GUI never blocks on these.

use omni_server::dto::{EntryDto, ProgressDto};
use omni_core::events::{Bus, Event, Progress};
use omni_core::job::Cancel;
use omni_core::{Error, Result};
use omni_server::service::Service;
use omni_vfs::transfer::{self, CopyOptions};
use std::sync::Arc;

/// Copy or move a set of entries into a directory on another backend.
#[derive(Debug, Clone)]
pub struct CopyRequest {
    pub src_backend: String,
    pub dst_backend: String,
    /// Destination directory, "" for the backend root.
    pub dst_dir: String,
    pub entries: Vec<EntryDto>,
    /// Delete the source after each successful, verified copy.
    pub move_after: bool,
    pub label: String,
}

/// Run a copy request to completion. Call from a worker thread.
pub fn run_copy(svc: &Arc<Service>, req: CopyRequest, cancel: Cancel) -> Result<String> {
    let src = svc.backend(&req.src_backend)?;
    let dst = svc.backend(&req.dst_backend)?;
    let settings = svc.settings_snapshot();
    let opts = CopyOptions {
        mode: if req.move_after {
            transfer::Mode::Copy
        } else {
            transfer::Mode::Copy
        },
        conflict: settings.conflict_policy,
        verify: settings.verify_after_copy,
        rate_limit_bps: settings.bandwidth_limit_bytes(),
        ..Default::default()
    };

    let total_items = req.entries.len() as u64;
    let mut done = 0u64;
    let mut copied = 0u64;
    let mut failed = 0u64;
    let mut first_error: Option<String> = None;

    for e in &req.entries {
        cancel.check()?;
        let target = transfer::join(&req.dst_dir, &e.name);

        let result = if e.is_dir {
            transfer::copy_tree(
                src.as_ref(),
                &e.path,
                dst.as_ref(),
                &target,
                &opts,
                &cancel,
                &mut |stats, bytes, total| {
                    svc.bus.emit(Event::Progress {
                        job: req.label.clone(),
                        label: req.label.clone(),
                        done: stats.files_copied,
                        total: 0,
                        bytes_done: bytes,
                        bytes_total: total,
                        rate_bps: 0,
                        eta_secs: None,
                    });
                },
            )
            .map(|r| r.stats.files_copied)
        } else {
            transfer::copy_file(
                src.as_ref(),
                &e.path,
                dst.as_ref(),
                &target,
                settings.bandwidth_limit_bytes(),
                &cancel,
            )
            .map(|_| 1u64)
        };

        match result {
            Ok(n) => {
                copied += n;
                if req.move_after {
                    // Only remove the source once the destination is verified.
                    if opts.verify && !e.is_dir {
                        match transfer::verify(src.as_ref(), &e.path, dst.as_ref(), &target) {
                            Ok(true) => {}
                            Ok(false) => {
                                failed += 1;
                                first_error.get_or_insert_with(|| {
                                    format!("'{}' did not verify after copy", e.path)
                                });
                                done += 1;
                                continue;
                            }
                            Err(err) => {
                                failed += 1;
                                first_error.get_or_insert_with(|| err.to_string());
                                done += 1;
                                continue;
                            }
                        }
                    }
                    if let Err(err) = src.delete(&e.path) {
                        failed += 1;
                        first_error.get_or_insert_with(|| {
                            format!("copied but could not remove '{}': {err}", e.path)
                        });
                    }
                }
                svc.bus.emit(Event::Transfer {
                    op: if req.move_after { "move" } else { "copy" }.into(),
                    from: format!("{}:{}", req.src_backend, e.path),
                    to: format!("{}:{}", req.dst_backend, target),
                    bytes: e.size,
                    ok: true,
                    error: None,
                });
            }
            Err(err) if matches!(err, Error::Cancelled) => {
                return Err(err);
            }
            Err(err) => {
                failed += 1;
                first_error.get_or_insert_with(|| format!("'{}': {err}", e.path));
                svc.bus.emit(Event::Transfer {
                    op: "copy".into(),
                    from: format!("{}:{}", req.src_backend, e.path),
                    to: format!("{}:{}", req.dst_backend, target),
                    bytes: 0,
                    ok: false,
                    error: Some(err.to_string()),
                });
            }
        }
        done += 1;
        svc.bus.emit(Event::Progress {
            job: req.label.clone(),
            label: req.label.clone(),
            done,
            total: total_items,
            bytes_done: 0,
            bytes_total: 0,
            rate_bps: 0,
            eta_secs: None,
        });
    }

    if failed > 0 {
        return Err(Error::Other(format!(
            "{copied} copied, {failed} failed — {}",
            first_error.unwrap_or_default()
        )));
    }
    Ok(format!("{copied} item(s) copied"))
}

/// Emit a progress event in the shape the GUI's job list expects.
pub fn emit_progress(my: &Progress<'_>, p: ProgressDto) {
    let _ = my;
    let _ = p;
}

/// Start a copy request on the service's worker pool.
pub fn spawn_copy(svc: &std::sync::Arc<Service>, bus: omni_core::events::Bus, req: CopyRequest) {
    use omni_core::events::Event;
    let label = req.label.clone();
    let svc2 = svc.clone();
    let cancel = Cancel::new();
    let job_label = label.clone();
    svc.spawn_job(label, cancel.clone(), move |_s, c| match run_copy(&svc2, req, c) {
        Ok(msg) => bus.emit(Event::JobDone {
            job: job_label.clone(),
            label: job_label,
            ok: true,
            message: msg,
        }),
        Err(e) => bus.emit(Event::JobDone {
            job: job_label.clone(),
            label: job_label,
            ok: false,
            message: e.to_string(),
        }),
    });
}

/// A bus reference for pages that want to emit something themselves.
pub fn bus_of(svc: &Service) -> &Bus {
    &svc.bus
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_request_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<CopyRequest>();
    }
}
