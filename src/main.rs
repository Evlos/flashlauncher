#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::rc::Rc;

use gpui::{Application, QuitMode};
use gpui_platform_windows::WindowsPlatform;

use flashlauncher::cli::{self, CliAction};
use flashlauncher::config;
use flashlauncher::platform::{self, PlatformEvent};
use flashlauncher::ui;

fn main() {
    platform::enable_dpi_awareness();

    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let opts = match cli::parse_args(args) {
        Ok(opts) => opts,
        Err(err) => {
            cli::ensure_console();
            cli::write_stdout(&format!("flashlauncher: {err}\n"));
            std::process::exit(2);
        }
    };

    let exe_dir = config::exe_dir();
    let config_path = config::resolve_config_path(&exe_dir, opts.config_path.as_deref());
    let cfg = config::load_config(&config_path, &opts.overrides);

    let (show_popup, open_settings) = match &opts.action {
        CliAction::Help => {
            cli::ensure_console();
            cli::write_stdout(cli::help_text());
            return;
        }
        CliAction::Calc(expr) => std::process::exit(cli::run_calc_mode(expr)),
        CliAction::List(file) => std::process::exit(cli::run_list_mode(&cfg, file.as_deref())),
        CliAction::Bench { dpi } => std::process::exit(cli::run_bench_mode(&cfg, *dpi)),
        CliAction::LayoutCheck { dpi } => std::process::exit(cli::run_layout_check(*dpi)),
        CliAction::RenderSample {
            out,
            synthetic,
            dpi,
            layout_out,
        } => std::process::exit(cli::run_render_sample(
            &cfg,
            out.as_deref(),
            *synthetic,
            *dpi,
            layout_out.as_deref(),
        )),
        CliAction::Run {
            show_popup,
            open_settings,
        } => (*show_popup, *open_settings),
    };

    // Single instance: a second launch asks the running instance to show its
    // popup instead of starting another tray process.
    let instance = platform::acquire_single_instance();
    if !instance.is_primary() {
        platform::signal_existing_instance_show();
        return;
    }

    let (platform_tx, platform_rx) = async_channel::unbounded::<PlatformEvent>();
    let (platform_client, platform_thread) =
        platform::start_platform(cfg.hotkey.clone(), platform_tx);

    let platform_impl = match WindowsPlatform::new(false) {
        Ok(p) => Rc::new(p),
        Err(err) => {
            cli::ensure_console();
            cli::write_stdout(&format!(
                "flashlauncher: failed to initialize windowing: {err}\n"
            ));
            platform_thread.shutdown();
            std::process::exit(1);
        }
    };
    // The launcher lives in the tray: closing the popup/settings window must
    // never quit the application. Only the tray menu (or OS shutdown) quits.
    let app = Application::with_platform(platform_impl).with_quit_mode(QuitMode::Explicit);
    let config_path_for_ui = config_path.clone();
    app.run(move |cx| {
        ui::start(
            cx,
            cfg,
            config_path_for_ui,
            platform_client,
            platform_rx,
            show_popup,
            open_settings,
        );
    });

    platform_thread.shutdown();
    drop(instance);
}
