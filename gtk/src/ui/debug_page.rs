//! Debugging: where the app runs from, its identity, and the logs of the
//! discovery and of the HTTP requests.

use super::widgets::{self, label_with, row, section};
use super::{App, Page};
use crate::config::Settings;
use crate::i18n::{self, tr};
use crate::identity::Identity;
use crate::util;
use gtk::prelude::*;
use std::rc::Weak;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    Discovery,
    Http,
}

pub struct DebugPage {
    pub root: gtk::Box,
    pub logs: gtk::Box,
    logs_title: gtk::Label,
    lines: gtk::Box,
    empty: gtk::Label,
}

fn on_click(button: &gtk::Button, app: &Weak<App>, run: impl Fn(&std::rc::Rc<App>) + 'static) {
    button.connect_clicked({
        let app = app.clone();
        move |_| {
            if let Some(app) = app.upgrade() {
                run(&app);
            }
        }
    });
}

impl DebugPage {
    pub fn new(app: &Weak<App>, identity: &Identity, dir: &std::path::Path) -> Self {
        let (root, _, content) = widgets::sub_page(app, &tr("gtk.settings.debugging"));
        let (outer, panel) = section(&tr("gtk.settings.debugging"));
        content.append(&outer);
        let value = |text: &str| {
            let value = label_with(text, &["dim-label"]);
            value.set_selectable(true);
            value.set_xalign(1.0);
            value.set_max_width_chars(48);
            value.set_wrap_mode(gtk::pango::WrapMode::Char);
            value
        };
        let path = |path: std::io::Result<std::path::PathBuf>| {
            path.map(|path| path.display().to_string())
                .unwrap_or_default()
        };
        for (name, text) in [
            (
                tr("deviceDetailsPage.info.version"),
                env!("CARGO_PKG_VERSION").to_string(),
            ),
            (tr("gtk.debug.executable"), path(std::env::current_exe())),
            (
                tr("gtk.debug.workingDirectory"),
                path(std::env::current_dir()),
            ),
            (tr("gtk.debug.settingsPath"), dir.display().to_string()),
            (
                tr("gtk.debug.arguments"),
                format!("{:?}", std::env::args().skip(1).collect::<Vec<_>>()),
            ),
            (
                tr("settingsTab.general.language"),
                i18n::locale().to_string(),
            ),
            (
                "GTK".to_string(),
                format!(
                    "{}.{}.{}",
                    gtk::major_version(),
                    gtk::minor_version(),
                    gtk::micro_version()
                ),
            ),
        ] {
            panel.append(&row(&name, None, &value(&text)));
        }

        let (outer, panel) = section(&tr("gtk.debug.security"));
        content.append(&outer);
        panel.append(&row(
            &tr("gtk.device.fingerprint"),
            None,
            &value(&identity.fingerprint),
        ));
        let copy = widgets::text_button("edit-copy-symbolic", &tr("general.copy"));
        on_click(&copy, app, |app| app.copy(&app.identity.cert_pem));
        panel.append(&row(&tr("gtk.debug.certificate"), None, &copy));
        let renew = widgets::text_button("view-refresh-symbolic", &tr("gtk.debug.newIdentity"));
        on_click(&renew, app, |app| {
            let weak = app.weak();
            widgets::confirm(
                app.window.upcast_ref(),
                &tr("gtk.debug.newIdentity"),
                &tr("gtk.debug.newIdentityText"),
                &tr("general.confirm"),
                move || {
                    let Some(app) = weak.upgrade() else {
                        return;
                    };
                    let path = app.dir.join("identity.pem");
                    let result = std::fs::remove_file(&path)
                        .map_err(anyhow::Error::from)
                        .and_then(|()| Identity::load_or_generate(&app.dir));
                    match result {
                        Ok(_) => widgets::message(
                            app.window.upcast_ref(),
                            &tr("gtk.debug.newIdentity"),
                            &tr("gtk.debug.newIdentityDone"),
                        ),
                        Err(err) => app.toast(&format!("{}: {err:#}", tr("general.error"))),
                    }
                },
            );
        });
        panel.append(&row(&tr("gtk.debug.newIdentity"), None, &renew));

        let buttons = widgets::hbox(8);
        buttons.set_margin_top(12);
        for (text, kind) in [
            (tr("gtk.debug.discovery"), LogKind::Discovery),
            (tr("gtk.debug.httpLogs"), LogKind::Http),
        ] {
            let button = gtk::Button::with_label(&text);
            on_click(&button, app, move |app| {
                app.log_kind.set(kind);
                app.show_page(Page::Logs);
            });
            buttons.append(&button);
        }
        let clear = gtk::Button::with_label(&tr("gtk.debug.clearSettings"));
        clear.add_css_class("destructive-action");
        on_click(&clear, app, |app| {
            let weak = app.weak();
            widgets::confirm(
                app.window.upcast_ref(),
                &tr("gtk.debug.clearSettings"),
                &tr("gtk.debug.clearSettingsText"),
                &tr("general.confirm"),
                move || {
                    if let Some(app) = weak.upgrade() {
                        let version = app.settings.borrow().last_version.clone();
                        app.update_settings(|settings| {
                            *settings = Settings {
                                last_version: version,
                                ..Settings::default()
                            }
                        });
                        app.rebuild_pages();
                    }
                },
            );
        });
        buttons.append(&clear);
        content.append(&buttons);

        // The log page, shared by both logs.
        let (logs, header, content) = widgets::sub_page(app, "");
        let logs_title = header
            .last_child()
            .and_downcast::<gtk::Label>()
            .unwrap_or_default();
        let copy = widgets::icon_button("edit-copy-symbolic", &tr("general.copy"));
        on_click(&copy, app, |app| {
            let text = app
                .log_lines(app.log_kind.get())
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n");
            app.copy(&text);
        });
        header.append(&copy);
        let clear = widgets::icon_button("edit-clear-all-symbolic", &tr("gtk.debug.clear"));
        on_click(&clear, app, |app| {
            app.clear_log(app.log_kind.get());
            app.ui().debug_page.refresh(app);
        });
        header.append(&clear);
        let empty = label_with(&tr("deviceDetailsPage.logs.empty"), &["dim-label"]);
        content.append(&empty);
        let lines = widgets::vbox(4);
        content.append(&lines);

        Self {
            root,
            logs,
            logs_title,
            lines,
            empty,
        }
    }

    /// Fills the log page with the log it was opened for, newest first.
    pub fn refresh(&self, app: &App) {
        let kind = app.log_kind.get();
        self.logs_title.set_text(&match kind {
            LogKind::Discovery => tr("gtk.debug.discovery"),
            LogKind::Http => tr("gtk.debug.httpLogs"),
        });
        widgets::clear(&self.lines);
        let lines = app.log_lines(kind);
        self.empty.set_visible(lines.is_empty());
        for line in lines {
            let text = label_with(&line, &["caption", "monospace"]);
            text.set_selectable(true);
            self.lines.append(&text);
        }
    }
}

/// A log line: the time and what happened.
pub fn line(unix: i64, text: &str) -> String {
    format!("[{}] {text}", util::format_time(unix))
}
