//! Every modal the app can open. One file, one frame, one button style, so a
//! dialog never looks like a different program.

use crate::app::Tab;
use crate::state::{App, Dialog};
use crate::theme::{Palette, Space, Tone, Type};
use crate::widgets::{self, Btn, Icon};
use egui::{Align, Layout, RichText, Ui, Vec2};
use omni_vfs::BackendKind;

pub fn draw(app: &mut App, ctx: &egui::Context, pal: &Palette) {
    if matches!(app.dialog, Dialog::None) {
        return;
    }
    egui::Modal::new(egui::Id::unique("omni-modal")).show(ctx, |ui| {
        ui.set_width(470.0);
        ui.set_max_height(560.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                frame(ui, pal, |ui| match &mut app.dialog {
                    Dialog::None => {}
                    Dialog::AddBackend(_) => add_backend(app, ui, pal),
                    Dialog::CreatePool(_) => create_pool(app, ui, pal),
                    Dialog::CreateJob(_) => create_job(app, ui, pal),
                    Dialog::CreateCluster(_) => create_cluster(app, ui, pal),
                    Dialog::Mount(_) => mount_dialog(app, ui, pal),
                    Dialog::Confirm(_) => confirm(app, ui, pal),
                    Dialog::ProviderFields(_) => provider_fields(app, ui, pal),
                });
            });
    });
}

fn frame(ui: &mut Ui, pal: &Palette, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(pal.bg_raised)
        .stroke(egui::Stroke::new(1.0, pal.border_strong))
        .corner_radius(egui::CornerRadius::same(Space::RADIUS))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

fn title(ui: &mut Ui, pal: &Palette, text: &str, icon: Icon) {
    ui.horizontal(|ui| {
        icon.show(ui, 16.0, pal.accent);
        ui.add_space(6.0);
        ui.label(RichText::new(text).size(Type::H2).strong().color(pal.text));
    });
    ui.add_space(Space::MD);
}

pub fn clear_pending(app: &mut App) {
    app.pending_delete = None;
    app.pending_remove_disk = None;
    app.pending_remove_backend = None;
    app.pending_command = None;
}

fn error_line(ui: &mut Ui, pal: &Palette, msg: &Option<String>) {
    let Some(m) = msg else { return };
    ui.add_space(Space::SM);
    egui::Frame::new()
        .fill(pal.err.gamma_multiply(0.12))
        .corner_radius(egui::CornerRadius::same(Space::RADIUS_SM))
        .inner_margin(egui::Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                Icon::Error.show(ui, 13.0, pal.err);
                ui.label(RichText::new(m).size(Type::SMALL).color(pal.err));
            });
        });
}

fn field(ui: &mut Ui, pal: &Palette, label: &str, hint: &str, value: &mut String) {
    ui.label(
        RichText::new(label)
            .size(Type::TINY)
            .color(pal.text_dim)
            .strong(),
    );
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(f32::INFINITY)
            .hint_text(hint),
    );
    ui.add_space(Space::XS + 2.0);
}

// ------------------------------------------------------------------ add backend

fn add_backend(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let Dialog::AddBackend(st) = &mut app.dialog else {
        return;
    };
    let step = st.step;

    if step == 0 {
        title(ui, pal, "Add a backend", Icon::Plus);
        ui.label(
            RichText::new("Pick what you want to connect to.")
                .size(Type::SMALL)
                .color(pal.text_dim),
        );
        ui.add_space(Space::MD);
        let kinds = omni_server::registry::wizard_order();
        let supports = app.svc.registry().kinds();
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for k in kinds {
                if !supports.contains(&k) {
                    continue;
                }
                let selected = st.kind == Some(k);
                let label = k.label();
                if widgets::chip(ui, pal, label, selected).clicked() {
                    pick = Some(k);
                }
            }
        });
        ui.add_space(Space::MD);
        if let Some(k) = pick {
            st.kind = Some(k);
            st.step = 1;
            if st.name.is_empty() {
                st.name = k.label().to_string();
            }
            // Fill in the defaults declared by the backend.
            for f in app.svc.registry().fields_for(k) {
                if let Some(d) = f.default {
                    st.values.entry(f.key).or_insert(d);
                }
            }
        }
        if st.kind.is_some() && widgets::button(ui, pal, "Continue", Btn::Primary, Some(Icon::ChevronRight)).clicked() {
            st.step = 1;
        }
        return;
    }

    let kind = st.kind.unwrap_or(BackendKind::Local);
    title(ui, pal, &format!("Connect {}", kind.label()), kind_icon(kind));

    field(ui, pal, "Display name", "My Drive", &mut st.name);

    let fields = app.svc.registry().fields_for(kind);
    for f in fields {
        match f.kind {
            omni_vfs::FieldKind::Bool => {
                let v = st.values.entry(f.key.clone()).or_default();
                let mut on = v == "true" || v == "1";
                if ui.checkbox(&mut on, f.label.clone()).changed() {
                    *v = on.to_string();
                }
            }
            omni_vfs::FieldKind::Number => {
                let v = st.values.entry(f.key.clone()).or_insert_with(|| f.default.clone().unwrap_or_default());
                ui.label(RichText::new(&f.label).size(Type::TINY).color(pal.text_dim).strong());
                ui.add(egui::DragValue::new(&mut 0u32).speed(0.0).prefix(""));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(v).desired_width(f32::INFINITY));
                });
                if let Some(h) = &f.help {
                    ui.label(RichText::new(h).size(Type::TINY).color(pal.text_faint));
                }
                ui.add_space(Space::XS);
            }
            omni_vfs::FieldKind::Password => {
                let v = st.values.entry(f.key.clone()).or_default();
                ui.label(RichText::new(&f.label).size(Type::TINY).color(pal.text_dim).strong());
                ui.add(
                    egui::TextEdit::singleline(v)
                        .password(true)
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(Space::XS);
            }
            _ => {
                let v = st.values.entry(f.key.clone()).or_insert_with(|| f.default.clone().unwrap_or_default());
                let hint = f.help.clone().unwrap_or_default();
                field(ui, pal, &f.label, &hint, v);
            }
        }
    }

    // WebDAV, S3 and the rest take a username/password pair we keep out of the
    // config file entirely.
    if kind != BackendKind::Local {
        ui.add_space(Space::SM);
        widgets::divider(ui, pal);
        ui.label(RichText::new("Credentials").size(Type::TINY).color(pal.text_faint).strong());
        field(ui, pal, "Username", "user", &mut st.username);
        ui.label(RichText::new("Password").size(Type::TINY).color(pal.text_dim).strong());
        ui.add(egui::TextEdit::singleline(&mut st.password).password(true).desired_width(f32::INFINITY));
        ui.label(
            RichText::new("Stored with owner-only permissions, never in the config file.")
                .size(Type::TINY)
                .color(pal.text_faint),
        );
    }

    error_line(ui, pal, &st.error);
    ui.add_space(Space::MD);
    let mut go = false;
    let mut back_step = false;
    let mut cancel_all = false;
    ui.horizontal_centered(|ui| {
        if widgets::button(ui, pal, "Back", Btn::Quiet, Some(Icon::ChevronLeft)).clicked() {
            back_step = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, pal, "Connect", Btn::Primary, Some(Icon::Check)).clicked() {
                go = true;
            }
            if widgets::button(ui, pal, "Cancel", Btn::Quiet, None).clicked() {
                cancel_all = true;
            }
        });
    });
    if cancel_all {
        app.dialog = Dialog::None;
        return;
    }

    if back_step {
        if st.step == 1 {
            st.step = 0;
        } else {
            app.dialog = Dialog::None;
        }
        return;
    }

    if go {
        // Take the state out of the enum so `app` is free to be used.
        let (name, values, user, pass) = {
            let Dialog::AddBackend(st) = &app.dialog else { return };
            (
                st.name.clone(),
                st.values.clone(),
                st.username.clone(),
                st.password.clone(),
            )
        };
        let existing: Vec<String> = app.backends.iter().map(|b| b.id.clone()).collect();
        let id = omni_server::config::next_id(&name, &existing);
        let mut cfg = omni_vfs::ProviderConfig::new(id, name.clone(), kind);
        cfg.options = values;
        let creds = omni_vfs::Credentials {
            username: (!user.is_empty()).then(|| user.clone()),
            password: (!pass.is_empty()).then(|| pass.clone()),
            ..Default::default()
        };
        match app.svc.add_backend(cfg, creds) {
            Ok(()) => {
                app.dialog = Dialog::None;
                app.refresh_all();
                app.banner = Some((format!("{name} connected"), Tone::Ok));
            }
            Err(e) => {
                if let Dialog::AddBackend(st) = &mut app.dialog {
                    st.error = Some(e.to_string());
                }
            }
        }
    }
}

fn kind_icon(k: BackendKind) -> Icon {
    match k {
        BackendKind::Local => Icon::Disk,
        BackendKind::Pool => Icon::Pool,
        BackendKind::Cluster => Icon::Cluster,
        BackendKind::Sftp | BackendKind::Ftp | BackendKind::Smb => Icon::Server,
        BackendKind::S3 => Icon::Database,
        _ => Icon::Cloud,
    }
}

// ------------------------------------------------------------------ provider fields

fn provider_fields(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let Dialog::ProviderFields(st) = &mut app.dialog else {
        return;
    };
    let kind = st.kind;
    title(ui, pal, kind.label(), kind_icon(kind));
    let name = st.name.clone();
    let mut n = name;
    field(ui, pal, "Display name", "", &mut n);
    let fields = app.svc.registry().fields_for(kind);
    for f in fields {
        let v = st
            .values
            .entry(f.key.clone())
            .or_insert_with(|| f.default.clone().unwrap_or_default());
        field(ui, pal, &f.label, f.help.as_deref().unwrap_or(""), v);
    }
    error_line(ui, pal, &st.error);
    ui.add_space(Space::MD);
    let mut done = false;
    let mut cancel = false;
    ui.horizontal_centered(|ui| {
        if widgets::button(ui, pal, "Cancel", Btn::Quiet, None).clicked() {
            cancel = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, pal, "Save", Btn::Primary, Some(Icon::Check)).clicked() {
                done = true;
            }
        });
    });
    if cancel {
        app.dialog = Dialog::None;
    }
    if done {
        if let Dialog::ProviderFields(st) = &mut app.dialog {
            st.name = n;
            if st.name.trim().is_empty() {
                st.error = Some("Give it a name".into());
                return;
            }
            let existing: Vec<String> = app.backends.iter().map(|b| b.id.clone()).collect();
            let id = omni_server::config::next_id(&st.name, &existing);
            let mut cfg = omni_vfs::ProviderConfig::new(id, st.name.clone(), kind);
            cfg.options = st.values.clone();
            let creds = omni_vfs::Credentials {
                username: (!st.username.is_empty()).then(|| st.username.clone()),
                password: (!st.password.is_empty()).then(|| st.password.clone()),
                ..Default::default()
            };
            match app.svc.add_backend(cfg, creds) {
                Ok(()) => {
                    app.dialog = Dialog::None;
                    app.refresh_all();
                }
                Err(e) => st.error = Some(e.to_string()),
            }
        }
    }
}

// ------------------------------------------------------------------ create pool

fn create_pool(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let Dialog::CreatePool(st) = &mut app.dialog else {
        return;
    };
    title(ui, pal, "New drive pool", Icon::Pool);
    ui.label(
        RichText::new(
            "Pick two or more folders on different disks. Files are stored on them \
             with as many copies as you choose; each stays an ordinary file.",
        )
        .size(Type::SMALL)
        .color(pal.text_dim),
    );
    ui.add_space(Space::MD);

    field(ui, pal, "Pool name", "Media", &mut st.name);

    ui.label(RichText::new("Member folders").size(Type::TINY).color(pal.text_dim).strong());
    let mut remove = None;
    for d in &st.disks {
        ui.horizontal_centered(|ui| {
            Icon::Disk.show(ui, 13.0, pal.info);
            ui.label(RichText::new(omni_core::fmt::middle_truncate(d, 44)).size(Type::SMALL));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::button(ui, pal, "", Btn::Ghost, Some(Icon::Close)).clicked() {
                    remove = Some(d.clone());
                }
            });
        });
    }
    if let Some(r) = remove {
        st.disks.retain(|d| d != &r);
    }

    let mut draft = st.browse.clone().unwrap_or_default();
    ui.horizontal_centered(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut draft)
                .desired_width(ui.available_width() - 70.0)
                .hint_text("/mnt/disk1/media"),
        );
        if widgets::button(ui, pal, "Add", Btn::Quiet, Some(Icon::Plus)).clicked()
            && !draft.trim().is_empty()
        {
            let p = draft.trim().to_string();
            if !st.disks.contains(&p) {
                st.disks.push(p);
            }
            draft.clear();
        }
    });
    st.browse = Some(draft);
    ui.label(
        RichText::new("Paste an absolute path to each member folder.")
            .size(Type::TINY)
            .color(pal.text_faint),
    );

    ui.add_space(Space::MD);
    ui.label(RichText::new("Copies of each file").size(Type::TINY).color(pal.text_dim).strong());
    ui.horizontal(|ui| {
        for d in 1u8..=3 {
            let active = st.duplication == d;
            if widgets::chip(ui, pal, &format!("x{d}"), active).clicked() {
                st.duplication = d;
            }
        }
    });
    ui.label(
        RichText::new(match st.duplication {
            1 => "No redundancy: one disk failing loses its files.",
            2 => "Two copies on different disks: survives one disk failing.",
            _ => "Three copies: survives two disks failing. Needs three members.",
        })
        .size(Type::TINY)
        .color(if st.duplication == 1 { pal.warn } else { pal.text_faint }),
    );

    error_line(ui, pal, &st.error);
    ui.add_space(Space::MD);
    let mut create = false;
    let mut cancel = false;
    ui.horizontal_centered(|ui| {
        if widgets::button(ui, pal, "Cancel", Btn::Quiet, None).clicked() {
            cancel = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let ready = !st.name.trim().is_empty() && !st.disks.is_empty();
            ui.add_enabled_ui(ready, |ui| {
                if widgets::button(ui, pal, "Create pool", Btn::Primary, Some(Icon::Check)).clicked() {
                    create = true;
                }
            });
        });
    });
    if cancel {
        app.dialog = Dialog::None;
        return;
    }
    if create {
        let Dialog::CreatePool(st) = &app.dialog else { return };
        match app.svc.create_pool(&st.name, &st.disks, st.duplication) {
            Ok(_) => {
                app.dialog = Dialog::None;
                app.load_pools();
                app.go(Tab::Pools);
                app.banner = Some(("Pool created".into(), Tone::Ok));
            }
            Err(e) => {
                if let Dialog::CreatePool(st) = &mut app.dialog {
                    st.error = Some(e.to_string());
                }
            }
        }
    }
}

// ------------------------------------------------------------------ create job

fn create_job(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let backends = app.backend_options();
    let Dialog::CreateJob(st) = &mut app.dialog else {
        return;
    };
    title(ui, pal, "New sync job", Icon::Sync);

    field(ui, pal, "Job name", "Backup photos", &mut st.name);
    if st.src_backend.is_empty() {
        if let Some((id, _)) = backends.first() {
            st.src_backend = id.clone();
        }
    }
    if st.dst_backend.is_empty() {
        if let Some((id, _)) = backends.get(1).or(backends.first()) {
            st.dst_backend = id.clone();
        }
    }
    if st.mode.is_empty() {
        st.mode = "copy".into();
    }

    backend_picker(ui, pal, "Source", &backends, &mut st.src_backend);
    field(ui, pal, "Source folder", "", &mut st.src_path);
    backend_picker(ui, pal, "Destination", &backends, &mut st.dst_backend);
    field(ui, pal, "Destination folder", "", &mut st.dst_path);

    ui.label(RichText::new("Mode").size(Type::TINY).color(pal.text_dim).strong());
    ui.horizontal_wrapped(|ui| {
        for m in omni_vfs::transfer::Mode::ALL {
            let key = mode_key(m);
            if widgets::chip(ui, pal, m.label(), st.mode == key).clicked() {
                st.mode = key.to_string();
            }
        }
    });
    ui.add_space(Space::SM);

    ui.label(RichText::new("Schedule (cron)").size(Type::TINY).color(pal.text_dim).strong());
    ui.add(egui::TextEdit::singleline(&mut st.schedule).hint_text("0 3 * * *").desired_width(f32::INFINITY));
    let cron_ok = st.schedule.trim().is_empty() || omni_sync_is_valid(&st.schedule);
    ui.label(
        RichText::new(if st.schedule.trim().is_empty() {
            "Runs on demand only".to_string()
        } else if cron_ok {
            "minute hour day-of-month month day-of-week".to_string()
        } else {
            "Not a valid 5-field cron expression".to_string()
        })
        .size(Type::TINY)
        .color(if cron_ok { pal.text_faint } else { pal.err }),
    );

    error_line(ui, pal, &st.error);
    ui.add_space(Space::MD);
    let mut create = false;
    let mut cancel = false;
    ui.horizontal_centered(|ui| {
        if widgets::button(ui, pal, "Cancel", Btn::Quiet, None).clicked() {
            cancel = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, pal, "Create job", Btn::Primary, Some(Icon::Check)).clicked() {
                create = true;
            }
        });
    });
    if cancel {
        app.dialog = Dialog::None;
        return;
    }
    if create {
        let Dialog::CreateJob(st) = &app.dialog else { return };
        let job = omni_server::service_ext::NewJob {
            name: st.name.clone(),
            src_backend: st.src_backend.clone(),
            src_path: st.src_path.clone(),
            dst_backend: st.dst_backend.clone(),
            dst_path: st.dst_path.clone(),
            mode: st.mode.clone(),
            conflict: st.conflict.clone(),
            schedule: st.schedule.clone(),
        };
        match app.svc.create_job(job) {
            Ok(_) => {
                app.dialog = Dialog::None;
                app.load_jobs();
                app.go(Tab::Sync);
            }
            Err(e) => {
                if let Dialog::CreateJob(st) = &mut app.dialog {
                    st.error = Some(e.to_string());
                }
            }
        }
    }
}

fn mode_key(m: omni_vfs::transfer::Mode) -> &'static str {
    use omni_vfs::transfer::Mode as M;
    match m {
        M::Mirror => "mirror",
        M::Copy => "copy",
        M::Sync => "sync",
        M::Incremental => "incremental",
        M::Backup => "backup",
    }
}

fn omni_sync_is_valid(expr: &str) -> bool {
    omni_sync::schedule::validate(expr).is_ok()
}

fn backend_picker(
    ui: &mut Ui,
    pal: &Palette,
    label: &str,
    options: &[(String, String)],
    value: &mut String,
) {
    ui.label(RichText::new(label).size(Type::TINY).color(pal.text_dim).strong());
    let current = options
        .iter()
        .find(|(id, _)| id == value)
        .map(|(_, n)| n.clone())
        .unwrap_or_else(|| "pick a backend".into());
    egui::ComboBox::from_id_salt(format!("pick-{label}"))
        .selected_text(current)
        .width(ui.available_width())
        .show_ui(ui, |ui| {
            for (id, name) in options {
                ui.selectable_value(value, id.clone(), name);
            }
        });
    ui.add_space(Space::XS);
}

// ------------------------------------------------------------------ create cluster

fn create_cluster(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let backends = app.backend_options();
    let Dialog::CreateCluster(st) = &mut app.dialog else {
        return;
    };
    title(ui, pal, "New cloud cluster", Icon::Cluster);
    ui.label(
        RichText::new(
            "Combine several cloud accounts into one volume. Files are spread across \
             them, with as many copies as you choose.",
        )
        .size(Type::SMALL)
        .color(pal.text_dim),
    );
    ui.add_space(Space::MD);
    field(ui, pal, "Cluster name", "Archive", &mut st.name);

    ui.label(RichText::new("Members").size(Type::TINY).color(pal.text_dim).strong());
    for (id, name) in &backends {
        let mut on = st.backends.contains(id);
        if ui.checkbox(&mut on, name).changed() {
            if on {
                st.backends.push(id.clone());
            } else {
                st.backends.retain(|x| x != id);
            }
        }
    }
    ui.add_space(Space::SM);
    ui.label(RichText::new("Copies").size(Type::TINY).color(pal.text_dim).strong());
    ui.horizontal(|ui| {
        for d in 1u8..=3 {
            if widgets::chip(ui, pal, &format!("x{d}"), st.redundancy == d).clicked() {
                st.redundancy = d;
            }
        }
    });
    error_line(ui, pal, &st.error);
    ui.add_space(Space::MD);
    let mut create = false;
    let mut cancel = false;
    ui.horizontal_centered(|ui| {
        if widgets::button(ui, pal, "Cancel", Btn::Quiet, None).clicked() {
            cancel = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_enabled_ui(!st.backends.is_empty() && !st.name.trim().is_empty(), |ui| {
                if widgets::button(ui, pal, "Create", Btn::Primary, Some(Icon::Check)).clicked() {
                    create = true;
                }
            });
        });
    });
    if cancel {
        app.dialog = Dialog::None;
        return;
    }
    if create {
        let Dialog::CreateCluster(st) = &app.dialog else { return };
        match app.svc.create_cluster(&st.name, &st.backends, st.redundancy) {
            Ok(_) => {
                app.dialog = Dialog::None;
                app.load_clusters();
                app.go(Tab::Cluster);
            }
            Err(e) => {
                if let Dialog::CreateCluster(st) = &mut app.dialog {
                    st.error = Some(e.to_string());
                }
            }
        }
    }
}

// ------------------------------------------------------------------ mount

fn mount_dialog(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let backends = app.backend_options();
    let Dialog::Mount(st) = &mut app.dialog else {
        return;
    };
    title(ui, pal, "Mount a folder as a drive", Icon::Mount);
    if st.backend.is_empty() {
        if let Some((id, _)) = backends.first() {
            st.backend = id.clone();
        }
    }
    if st.mountpoint.is_empty() {
        st.mountpoint = default_mountpoint(&st.backend);
    }
    backend_picker(ui, pal, "Backend", &backends, &mut st.backend);
    field(ui, pal, "Folder inside the backend", "photos/2019", &mut st.path);
    field(ui, pal, "Mount point", "", &mut st.mountpoint);
    ui.horizontal(|ui| {
        let mut ro = st.read_only;
        if ui.checkbox(&mut ro, "Read-only").changed() {
            st.read_only = ro;
        }
        let mut persist = st.persist;
        if ui.checkbox(&mut persist, "Remount at startup").changed() {
            st.persist = persist;
        }
    });
    ui.add_space(Space::SM);
    let fuse = app.svc.info().fuse_available;
    ui.label(
        RichText::new(if fuse {
            "This machine can mount (FUSE is available)."
        } else {
            "This machine cannot mount filesystems right now — the backend will explain why."
        })
        .size(Type::TINY)
        .color(if fuse { pal.text_faint } else { pal.warn }),
    );
    error_line(ui, pal, &st.error);
    ui.add_space(Space::MD);
    let mut go = false;
    let mut cancel = false;
    ui.horizontal_centered(|ui| {
        if widgets::button(ui, pal, "Cancel", Btn::Quiet, None).clicked() {
            cancel = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::button(ui, pal, "Mount", Btn::Primary, Some(Icon::Mount)).clicked() {
                go = true;
            }
        });
    });
    if cancel {
        app.dialog = Dialog::None;
        return;
    }
    if go {
        let Dialog::Mount(st) = &app.dialog else { return };
        match app
            .svc
            .mount(&st.backend, &st.path, &st.mountpoint, st.read_only, st.persist)
        {
            Ok(_) => {
                app.dialog = Dialog::None;
                app.load_mounts();
            }
            Err(e) => {
                if let Dialog::Mount(st) = &mut app.dialog {
                    st.error = Some(e.to_string());
                }
            }
        }
    }
}

fn default_mountpoint(backend: &str) -> String {
    if cfg!(windows) {
        format!("{}:", free_letter())
    } else {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        format!("{home}/omnimount/{backend}")
    }
}

fn free_letter() -> char {
    for c in 'O'..='Z' {
        let p = format!("{c}:\\");
        if !std::path::Path::new(&p).exists() {
            return c;
        }
    }
    'O'
}

// ------------------------------------------------------------------ confirm

fn confirm(app: &mut App, ui: &mut Ui, pal: &Palette) {
    let Dialog::Confirm(st) = &mut app.dialog else {
        return;
    };
    let title_text = st.title.clone();
    let body = st.body.clone();
    let danger = st.danger;
    title(ui, pal, &title_text, if danger { Icon::Warn } else { Icon::Info });
    ui.label(RichText::new(body).size(Type::BODY).color(pal.text_dim));
    ui.add_space(Space::MD);
    let mut go = false;
    let mut cancel = false;
    ui.horizontal(|ui| {
        if widgets::button(ui, pal, "Cancel", Btn::Quiet, None).clicked() {
            cancel = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let kind = if danger { Btn::Danger } else { Btn::Primary };
            let label = if danger { "Delete" } else { "Continue" };
            if widgets::button(ui, pal, label, kind, None).clicked() {
                go = true;
            }
        });
    });
    if cancel {
        app.dialog = Dialog::None;
        clear_pending(app);
        return;
    }
    if go {
        // A delete confirmation carries the paths in `pending_delete`.
        if let Some((left, paths)) = app.pending_delete.clone() {
            let backend = if left {
                app.left.backend.clone()
            } else {
                app.right.backend.clone()
            };
            match app.svc.delete_paths(&backend, &paths) {
                Ok(n) => app.banner = Some((format!("{n} item(s) removed"), Tone::Ok)),
                Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
            }
            app.dialog = Dialog::None;
            clear_pending(app);
            app.load_pane(left);
            return;
        }
        // A duplicate cleanup.
        if let Some(paths) = app.pending_duplicate_cleanup.take() {
            let backend = app.analyze_backend.clone();
            match app.svc.cleanup(&backend, &paths) {
                Ok(m) => app.banner = Some((m, Tone::Ok)),
                Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
            }
            app.run_analysis();
            app.dialog = Dialog::None;
            return;
        }
        // A backend removal.
        if let Some(id) = app.pending_remove_backend.take() {
            match app.svc.remove_backend(&id) {
                Ok(_) => {
                    app.banner = Some(("Backend removed".into(), Tone::Ok));
                    app.refresh_all();
                }
                Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
            }
            app.dialog = Dialog::None;
            return;
        }
        // A disk removal.
        if let Some((pool, disk)) = app.pending_remove_disk.take() {
            match app.svc.pool_remove_disk(&pool, &disk) {
                Ok(_) => app.banner = Some(("Disk removed from the pool".into(), Tone::Ok)),
                Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
            }
            app.load_pools();
            app.dialog = Dialog::None;
            return;
        }
        // Any other confirmation carries a command, which may be a delete.
        if let Some(cmd) = app.pending_command.take() {
            use omni_server::dto::Command as C;
            match cmd {
                C::DeletePool { id } => match app.svc.delete_pool(&id) {
                    Ok(_) => app.banner = Some(("Pool deleted".into(), Tone::Ok)),
                    Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
                },
                C::PoolBalanceApply { id } => match app.svc.pool_balance_apply(&id) {
                    Ok(m) => app.banner = Some((m, Tone::Ok)),
                    Err(e) => app.banner = Some((e.to_string(), Tone::Err)),
                },
                other => app.run_command(other),
            }
            app.load_pools();
        }
        app.dialog = Dialog::None;
    }
}

/// The size of the panel a modal draws into.
pub fn modal_size(ui: &Ui) -> Vec2 {
    Vec2::new(ui.available_width().min(470.0), 0.0)
}
