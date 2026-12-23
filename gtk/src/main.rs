//! LocalSend for the Linux desktop: a GTK 4 front-end on top of the Rust
//! core (`packages/core`).

mod autostart;
mod backend;
mod config;
mod i18n;
mod identity;
mod migrate;
mod store;
mod tray;
mod ui;
mod util;

use config::Settings;
use gtk::prelude::*;
use gtk::{gio, glib};
use identity::Identity;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use store::JsonList;
use ui::{App, Startup};

pub const APP_ID: &str = "org.localsend.localsend_app";
/// The Wayland app_id / X11 WM_CLASS of every window.
pub const WINDOW_CLASS: &str = "localsend";

const HELP: &str = "\
Usage: localsend [OPTIONS] [FILE…]

Share files to nearby devices. FILEs are added to the send selection (of the
already running instance, if there is one).

Options:
  --hidden                   Start in the tray, without showing the window
  -v, --verbose              Log more to the standard error
  --version                  Print the version
  --self-test                Build the whole UI without showing it and exit
                             (exit code 77 without a display)
  --screenshot PAGE FILE     Render PAGE with sample data to the PNG FILE, without
                             network. Pages: receive, send, settings,
                             settings-general, settings-receive, settings-send,
                             settings-network, settings-other, interfaces,
                             history, request, options, progress, web, about,
                             changelog, device, verify, troubleshoot, debug, logs

Files: $XDG_CONFIG_HOME/localsend (settings.toml, identity.pem, favorites.json,
history.json). Settings of the former Flutter app are imported on first start.
";

fn main() -> glib::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let verbose = args.iter().any(|arg| arg == "-v" || arg == "--verbose");
    tracing_subscriber::fmt()
        .with_max_level(match verbose {
            true => tracing::Level::DEBUG,
            false => tracing::Level::WARN,
        })
        .with_writer(std::io::stderr)
        .init();

    match args.get(1).map(String::as_str) {
        Some("--help" | "-h") => {
            print!("{HELP}");
            glib::ExitCode::SUCCESS
        }
        Some("--version") => {
            println!("localsend {}", env!("CARGO_PKG_VERSION"));
            glib::ExitCode::SUCCESS
        }
        Some("--self-test") => self_test(),
        Some("--screenshot") => match (args.get(2), args.get(3)) {
            (Some(page), Some(file)) => screenshot(page, Path::new(file)),
            _ => {
                eprint!("{HELP}");
                glib::ExitCode::FAILURE
            }
        },
        _ => run(),
    }
}

/// Makes every window report [`WINDOW_CLASS`]. On X11 that is the program
/// name already; on Wayland GTK sends the application ID when a window is
/// mapped, so it is replaced right after.
fn set_window_class() {
    glib::set_prgname(Some(WINDOW_CLASS));
    gtk::Window::toplevels().connect_items_changed(|list, position, _, added| {
        for index in position..position + added {
            let Some(window) = list.item(index).and_downcast::<gtk::Window>() else {
                continue;
            };
            window.connect_map(|window| {
                if let Some(toplevel) = window
                    .surface()
                    .and_downcast::<gdk_wayland::WaylandToplevel>()
                {
                    toplevel.set_application_id(WINDOW_CLASS);
                }
            });
        }
    });
}

fn load_css() {
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    #[allow(deprecated)]
    provider.load_from_data(include_str!("../data/style.css"));
    #[allow(deprecated)]
    gtk::style_context_add_provider_for_display(
        &display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

/// The normal run: one instance per session (D-Bus), later invocations
/// forward their files to it.
fn run() -> glib::ExitCode {
    let application = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    application.add_main_option(
        "hidden",
        glib::Char::from(0u8),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Start in the tray, without showing the window",
        None,
    );

    // Read in `main`; declared so that GApplication accepts it.
    application.add_main_option(
        "verbose",
        glib::Char::from(b'v'),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        "Log more to the standard error",
        None,
    );

    let hidden = Rc::new(Cell::new(false));
    let state: Rc<RefCell<Option<Rc<App>>>> = Rc::new(RefCell::new(None));

    application.connect_handle_local_options({
        let hidden = hidden.clone();
        move |_, options| {
            if options.contains("hidden") {
                hidden.set(true);
            }
            std::ops::ControlFlow::Continue(())
        }
    });

    application.connect_startup({
        let state = state.clone();
        move |application| {
            load_css();
            set_window_class();
            for (name, accept) in [
                ("accept", Some(true)),
                ("decline", Some(false)),
                ("show", None),
            ] {
                let action = gio::SimpleAction::new(name, None);
                action.connect_activate({
                    let state = state.clone();
                    move |_, _| {
                        let Some(app) = state.borrow().clone() else {
                            return;
                        };
                        if let Some(accept) = accept {
                            app.answer_pending(accept);
                        }
                        if accept != Some(false) {
                            app.present();
                        }
                    }
                });
                application.add_action(&action);
            }
        }
    });

    // The first activation creates the window; `--hidden` keeps it hidden then.
    let ensure = {
        let state = state.clone();
        move |application: &gtk::Application| -> (Rc<App>, bool) {
            if let Some(app) = state.borrow().clone() {
                return (app, false);
            }
            let app = App::new(application, load_startup(util::config_dir(), false));
            *state.borrow_mut() = Some(app.clone());
            (app, true)
        }
    };

    application.connect_activate({
        let ensure = ensure.clone();
        let hidden = hidden.clone();
        move |application| {
            let (app, first) = ensure(application);
            if !(first && hidden.get()) {
                app.present();
            }
        }
    });
    application.connect_open(move |application, files, _| {
        let (app, _) = ensure(application);
        app.add_paths(files.iter().filter_map(|file| file.path()).collect());
        app.present();
    });

    let code = application.run();
    // Network tasks may still hold the runtime; they end with the process.
    code
}

/// Loads (or creates) everything the app persists. Problems become warnings
/// shown in the window; the app always starts.
fn load_startup(dir: PathBuf, offline: bool) -> Startup {
    let mut warnings = Vec::new();
    if let Err(err) = std::fs::create_dir_all(&dir) {
        warnings.push(format!("Could not create {}: {err}", dir.display()));
    }

    let mut imported = None;
    let mut settings = match Settings::load(&dir) {
        Ok(Some(settings)) => settings,
        Ok(None) => {
            if !offline {
                imported =
                    migrate::flutter_preferences_path().and_then(|path| migrate::import(&path));
            }
            let settings = imported
                .as_ref()
                .map(|imported| imported.settings.clone())
                .unwrap_or_default();
            if !offline && let Err(err) = settings.save(&dir) {
                warnings.push(format!("{err:#}"));
            }
            settings
        }
        Err(err) => {
            let backup = dir.join("settings.toml.broken");
            let _ = std::fs::rename(dir.join("settings.toml"), &backup);
            warnings.push(format!(
                "{err:#}\n\nThe file was renamed to {} and the default settings are used.",
                backup.display()
            ));
            Settings::default()
        }
    };

    // "What's new" is for those coming from an older upstream version.
    let whats_new = imported.as_ref().is_some_and(|imported| imported.whats_new);
    if settings.last_version != env!("CARGO_PKG_VERSION") {
        settings.last_version = env!("CARGO_PKG_VERSION").to_string();
        if !offline && let Err(err) = settings.save(&dir) {
            warnings.push(format!("{err:#}"));
        }
    }

    let identity_path = dir.join("identity.pem");
    if let Some(identity) = imported
        .as_ref()
        .and_then(|imported| imported.identity.as_ref())
        && !identity_path.exists()
        && let Err(err) = identity.save(&identity_path)
    {
        warnings.push(format!(
            "Could not save {}: {err:#}",
            identity_path.display()
        ));
    }
    let identity = match Identity::load_or_generate(&dir) {
        Ok(identity) => identity,
        Err(err) => {
            let backup = dir.join("identity.pem.broken");
            let _ = std::fs::rename(&identity_path, &backup);
            warnings.push(format!(
                "{err:#}\n\nThe file was renamed to {} and a new identity is used.",
                backup.display()
            ));
            Identity::load_or_generate(&dir).unwrap_or_else(|_| {
                let cert = localsend::crypto::cert::generate_self_signed()
                    .expect("could not generate a certificate");
                Identity {
                    fingerprint: cert.fingerprint,
                    cert_pem: cert.certificate_pem,
                    key_pem: cert.private_key_pem,
                }
            })
        }
    };

    let mut favorites = JsonList::load(&dir, "favorites.json").unwrap_or_else(|err| {
        warnings.push(format!("{err:#}"));
        JsonList::load(Path::new("/nonexistent"), "favorites.json").expect("an empty list")
    });
    if let Some(imported) = imported
        && favorites.items.is_empty()
        && !imported.favorites.is_empty()
    {
        favorites.items = imported.favorites;
        if let Err(err) = favorites.save() {
            warnings.push(format!("{err:#}"));
        }
    }
    let history = JsonList::load(&dir, "history.json").unwrap_or_else(|err| {
        warnings.push(format!("{err:#}"));
        JsonList::load(Path::new("/nonexistent"), "history.json").expect("an empty list")
    });

    Startup {
        dir,
        settings,
        identity,
        favorites,
        history,
        warnings,
        whats_new,
        offline,
    }
}

/// A throwaway configuration for the test modes: nothing of the user's is
/// read or written.
fn offline_startup() -> Startup {
    let dir = std::env::temp_dir().join(format!("localsend-offline-{}", std::process::id()));
    let mut startup = load_startup(dir.clone(), true);
    startup.settings.alias = "Cute Tomato".to_string();
    startup.settings.destination = dirs::home_dir().map(|home| home.join("Downloads"));
    let _ = std::fs::remove_dir_all(&dir);
    startup
}

fn offline_application() -> gtk::Application {
    gtk::Application::builder()
        .application_id(format!("{APP_ID}.Offline"))
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build()
}

/// Builds every page without showing anything.
fn self_test() -> glib::ExitCode {
    if gtk::init().is_err() {
        eprintln!("self-test skipped: no display");
        return glib::ExitCode::from(77);
    }
    let application = offline_application();
    application.connect_activate(|application| {
        load_css();
        set_window_class();
        let app = App::new(application, offline_startup());
        for name in ui::demo::PAGES {
            if let Some(page) = ui::demo::page_by_name(name) {
                ui::demo::fill(&app, page);
            }
        }
        println!("self-test passed");
        app.quit();
    });
    application.run_with_args(&["localsend"])
}

/// Renders a page with sample data into a PNG, through the Cairo renderer.
fn screenshot(page: &str, file: &Path) -> glib::ExitCode {
    let Some(page) = ui::demo::page_by_name(page) else {
        eprintln!("Unknown page: {page}");
        return glib::ExitCode::FAILURE;
    };
    let file = file.to_path_buf();
    let result = Rc::new(Cell::new(false));
    let application = offline_application();
    application.connect_activate({
        let result = result.clone();
        move |application| {
            load_css();
            set_window_class();
            let app = App::new(application, offline_startup());
            ui::demo::fill(&app, page);
            app.present();
            let file = file.clone();
            let result = result.clone();
            // Give the window time to settle, then capture right after the
            // next frame was painted: only then is the layout complete (pages
            // that update every few hundred milliseconds are otherwise caught
            // mid-relayout and draw nothing).
            glib::timeout_add_local_once(Duration::from_millis(1500), move || {
                let Some(clock) = app.window.frame_clock() else {
                    eprintln!("The window has no frame clock");
                    app.quit();
                    return;
                };
                let done = Rc::new(Cell::new(false));
                clock.connect_after_paint({
                    let app = app.clone();
                    move |_| {
                        if done.replace(true) {
                            return;
                        }
                        match save_window_png(&app.window, &file) {
                            Ok(()) => result.set(true),
                            Err(err) => eprintln!("{err}"),
                        }
                        app.quit();
                    }
                });
                app.window.queue_draw();
            });
        }
    });
    application.run_with_args(&["localsend"]);
    if !result.get() {
        eprintln!("No screenshot was taken");
    }
    match result.get() {
        true => glib::ExitCode::SUCCESS,
        false => glib::ExitCode::FAILURE,
    }
}

fn save_window_png(window: &gtk::ApplicationWindow, file: &Path) -> Result<(), String> {
    let (width, height) = (window.width(), window.height());
    let paintable = gtk::WidgetPaintable::new(Some(window));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(&snapshot, f64::from(width), f64::from(height));
    let node = snapshot
        .to_node()
        .ok_or_else(|| format!("The window drew nothing ({width}x{height})"))?;
    let renderer = gtk::gsk::CairoRenderer::new();
    #[allow(deprecated)]
    renderer
        .realize(None::<&gtk::gdk::Surface>)
        .map_err(|err| format!("Could not start the renderer: {err}"))?;
    let bounds = gtk::graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
    let texture = renderer.render_texture(&node, Some(&bounds));
    renderer.unrealize();
    texture
        .save_to_png(file)
        .map_err(|err| format!("Could not save {}: {err}", file.display()))
}
