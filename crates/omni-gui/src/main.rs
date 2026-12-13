//! The native desktop window. `eframe` + `egui`, no web view and no JavaScript.
//!
//! Start it with `omnidrive` (or `omnidrive --tab pools`).

use omni_gui::app;
use omni_gui::state::App;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut tab = None;
    let mut data_dir = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--tab" | "-t" => tab = it.next(),
            "--data-dir" => data_dir = it.next(),
            "-h" | "--help" => {
                println!(
                    "omnidrive {}\n\n\
                     A native storage suite: drive pooling, cloud clusters, mounts,\n\
                     sync, disk health and usage analysis in one window.\n\n\
                     USAGE:\n    omnidrive [--tab <name>] [--data-dir <path>]\n\n\
                     OPTIONS:\n\
                     \x20   -t, --tab <name>   Open on a tab: dashboard, drives, explorer,\n\
                     \x20                      pools, cluster, mounts, analyze, sync,\n\
                     \x20                      health, settings\n\
                     \x20       --data-dir <p> Override the state directory\n\
                     \x20   -h, --help         Show this help\n\n\
                     ENVIRONMENT:\n\
                     \x20   OMNIDRIVE_DATA_DIR  Same as --data-dir\n\
                     \x20   RUST_LOG            Verbosity (error, warn, info, debug, trace)",
                    omni_core::VERSION
                );
                return Ok(());
            }
            other => {
                eprintln!("unknown argument: {other}\nTry --help.");
            }
        }
    }
    if let Some(d) = data_dir {
        std::env::set_var(omni_core::paths::DATA_ENV, d);
    }

    let mut app = match App::boot() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("OmniDrive could not start: {e}");
            eprintln!(
                "State directory: {}",
                omni_core::paths::data_dir().display()
            );
            std::process::exit(1);
        }
    };
    if let Some(t) = tab {
        app.go(omni_gui::app::Tab::from_key(&t));
    }

    let size = app.settings.window_size;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_min_inner_size([880.0, 560.0])
            .with_title("OmniDrive")
            .with_app_id("omnidrive"),
        ..Default::default()
    };

    eframe::run_native(
        "OmniDrive",
        options,
        Box::new(move |cc| {
            let pal = app.palette();
            omni_gui::theme::apply(
                &cc.egui_ctx,
                &pal,
                app.theme_pref(),
                app.settings.density,
                app.settings.ui_scale,
            );
            Ok(Box::new(Window { app }))
        }),
    )
}

/// The eframe application. Owns `App` and nothing else.
struct Window {
    app: App,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        app::draw(&mut self.app, ui);
    }

    fn save(&mut self, _storage: &mut dyn eframe::Storage) {
        self.app.settings.window_size = [1280.0, 820.0];
        self.app.save_settings();
    }
}
