//! The progress page of one transfer (sending or receiving).

use super::App;
use super::transfer::{Direction, FileState, Phase};
use super::widgets::{self, label, label_with};
use crate::i18n::{tr, tr_args};
use crate::util;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Weak;
use std::time::Instant;

struct FileRow {
    status: gtk::Label,
    progress: gtk::ProgressBar,
    open: gtk::Button,
    error: gtk::Button,
}

pub struct ProgressPage {
    pub root: gtk::Box,
    title: gtk::Label,
    peer: gtk::Label,
    phase: gtk::Label,
    files: gtk::ListBox,
    rows: RefCell<Vec<FileRow>>,
    total_title: gtk::Label,
    total: gtk::ProgressBar,
    stats: gtk::Label,
    /// Whether the counters below the total progress are shown.
    advanced: Cell<bool>,
    advanced_button: gtk::Button,
    cancel: gtk::Button,
    done: gtk::Button,
    open_folder: gtk::Button,
}

impl ProgressPage {
    pub fn new(app: &Weak<App>) -> Self {
        let root = widgets::vbox(8);
        root.add_css_class("page");
        let (header, back, title) = widgets::page_header(&tr("progressPage.titleSending"));
        back.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.go_back();
                }
            }
        });
        root.append(&header);
        let peer = label_with("", &["title-3"]);
        root.append(&peer);
        let phase = label_with("", &["dim-label"]);
        root.append(&phase);

        let files = gtk::ListBox::new();
        files.add_css_class("panel");
        files.set_selection_mode(gtk::SelectionMode::None);
        let scrolled = widgets::scrolled(&files);
        scrolled.set_margin_top(6);
        root.append(&scrolled);

        let total_title = label_with("", &["section-title"]);
        root.append(&total_title);
        let total = gtk::ProgressBar::new();
        root.append(&total);
        let stats = label_with("", &["dim-label"]);
        stats.set_visible(false);
        root.append(&stats);

        let buttons = widgets::hbox(8);
        buttons.set_halign(gtk::Align::End);
        buttons.set_margin_top(6);
        let advanced_button = widgets::text_button("view-more-symbolic", &tr("general.advanced"));
        advanced_button.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    let ui = app.ui();
                    let page = &ui.progress_page;
                    page.advanced.set(!page.advanced.get());
                    page.refresh(&app);
                }
            }
        });
        buttons.append(&advanced_button);
        let open_folder =
            widgets::text_button("folder-open-symbolic", &tr("receiveHistoryPage.openFolder"));
        let cancel = widgets::text_button("process-stop-symbolic", &tr("general.cancel"));
        cancel.add_css_class("destructive-action");
        let done = widgets::text_button("object-select-symbolic", &tr("general.done"));
        done.add_css_class("suggested-action");
        buttons.append(&open_folder);
        buttons.append(&cancel);
        buttons.append(&done);
        root.append(&buttons);

        open_folder.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    let chosen = app
                        .shown_transfer
                        .get()
                        .and_then(|id| app.transfers.borrow().get(&id)?.destination.clone());
                    let dir = chosen.unwrap_or_else(|| app.settings.borrow().destination_dir());
                    app.open_uri(&gtk::gio::File::for_path(dir).uri());
                }
            }
        });
        cancel.connect_clicked({
            let app = app.clone();
            move |_| {
                let Some(app) = app.upgrade() else {
                    return;
                };
                let Some(id) = app.shown_transfer.get() else {
                    return;
                };
                let weak = app.weak();
                widgets::confirm(
                    app.window.upcast_ref(),
                    &tr("dialogs.cancelSession.title"),
                    &tr("dialogs.cancelSession.content"),
                    &tr("general.confirm"),
                    move || {
                        let Some(app) = weak.upgrade() else {
                            return;
                        };
                        let direction = app.transfers.borrow().get(&id).map(|t| t.direction);
                        match direction {
                            Some(Direction::Receive) => app.cancel_receive(),
                            Some(Direction::Send) => app.cancel_send(id),
                            None => {}
                        }
                    },
                );
            }
        });
        done.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade()
                    && let Some(id) = app.shown_transfer.get()
                {
                    app.close_transfer(id);
                }
            }
        });

        Self {
            root,
            title,
            peer,
            phase,
            files,
            rows: RefCell::new(Vec::new()),
            total_title,
            total,
            stats,
            advanced: Cell::new(false),
            advanced_button,
            cancel,
            done,
            open_folder,
        }
    }

    /// Recreates the file rows for the shown transfer.
    pub fn rebuild(&self, app: &App) {
        widgets::clear_list(&self.files);
        let mut rows = Vec::new();
        let transfers = app.transfers.borrow();
        if let Some(transfer) = app.shown_transfer.get().and_then(|id| transfers.get(&id)) {
            for (index, file) in transfer.files.iter().enumerate() {
                let row = widgets::vbox(4);
                let line = widgets::hbox(8);
                line.append(&gtk::Image::from_icon_name(match transfer.is_message {
                    true => "insert-text-symbolic",
                    false => "text-x-generic-symbolic",
                }));
                let name = label(&file.name);
                name.set_hexpand(true);
                name.set_wrap(false);
                name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                line.append(&name);
                line.append(&label_with(&util::format_bytes(file.size), &["dim-label"]));
                let status = label_with("", &["caption"]);
                status.set_wrap(false);
                status.set_ellipsize(gtk::pango::EllipsizeMode::End);
                status.set_max_width_chars(30);
                line.append(&status);
                let open = widgets::icon_button(
                    "document-open-symbolic",
                    &tr("receiveHistoryPage.entryActions.open"),
                );
                open.add_css_class("flat");
                open.set_visible(false);
                open.connect_clicked({
                    let app = app.weak();
                    let id = transfer.id;
                    move |_| {
                        let Some(app) = app.upgrade() else {
                            return;
                        };
                        let path = app
                            .transfers
                            .borrow()
                            .get(&id)
                            .and_then(|transfer| transfer.files.get(index))
                            .and_then(|file| file.path.clone());
                        if let Some(path) = path {
                            app.open_path(&path);
                        }
                    }
                });
                line.append(&open);
                // The whole error: the status only has room for its start.
                let error = widgets::icon_button(
                    "dialog-information-symbolic",
                    &tr("dialogs.errorDialog.title"),
                );
                error.add_css_class("flat");
                error.set_visible(false);
                error.connect_clicked({
                    let app = app.weak();
                    let id = transfer.id;
                    move |_| {
                        let Some(app) = app.upgrade() else {
                            return;
                        };
                        let state = app
                            .transfers
                            .borrow()
                            .get(&id)
                            .and_then(|transfer| transfer.files.get(index))
                            .map(|file| file.state.clone());
                        if let Some(FileState::Failed(reason)) = state {
                            widgets::message(
                                app.window.upcast_ref(),
                                &tr("dialogs.errorDialog.title"),
                                &reason,
                            );
                        }
                    }
                });
                line.append(&error);
                row.append(&line);
                let progress = gtk::ProgressBar::new();
                progress.set_visible(false);
                row.append(&progress);
                self.files.append(&row);
                rows.push(FileRow {
                    status,
                    progress,
                    open,
                    error,
                });
            }
        }
        drop(transfers);
        *self.rows.borrow_mut() = rows;
        self.refresh(app);
    }

    pub fn refresh(&self, app: &App) {
        let mut transfers = app.transfers.borrow_mut();
        let Some(transfer) = app
            .shown_transfer
            .get()
            .and_then(|id| transfers.get_mut(&id))
        else {
            self.title.set_text(&tr("progressPage.titleSending"));
            self.peer.set_text("");
            self.phase.set_text("");
            self.cancel.set_visible(false);
            self.done.set_visible(true);
            self.open_folder.set_visible(false);
            return;
        };
        let rows = self.rows.borrow();
        if rows.len() != transfer.files.len() {
            drop(rows);
            drop(transfers);
            self.rebuild(app);
            return;
        }
        self.title.set_text(&match transfer.direction {
            Direction::Send => tr("progressPage.titleSending"),
            Direction::Receive => tr("progressPage.titleReceiving"),
        });
        self.peer.set_text(&transfer.peer_alias);
        let phase = match &transfer.phase {
            Phase::Preparing(text) => text.clone(),
            Phase::Waiting => tr("sendPage.waiting"),
            Phase::Running => String::new(),
            Phase::Finished => tr("general.finished"),
            Phase::Ended(reason) => reason.clone(),
        };
        self.phase.set_text(&phase);
        self.phase.set_visible(!phase.is_empty());
        if matches!(transfer.phase, Phase::Ended(_)) {
            self.phase.add_css_class("error-text");
        } else {
            self.phase.remove_css_class("error-text");
        }

        for (file, row) in transfer.files.iter().zip(rows.iter()) {
            let (status, progress) = match &file.state {
                FileState::Queued => (tr("general.queue"), None),
                FileState::Running => {
                    let fraction = file.done_bytes() as f64 / file.size.max(1) as f64;
                    (format!("{:.0} %", fraction * 100.0), Some(fraction))
                }
                FileState::Done => (tr("general.done"), None),
                FileState::Skipped => (tr("general.skipped"), None),
                FileState::Canceled => (tr("gtk.progress.canceled"), None),
                FileState::Failed(error) => (format!("{}: {error}", tr("general.error")), None),
            };
            row.status.set_text(&status);
            row.status.set_tooltip_text(Some(&status));
            if matches!(file.state, FileState::Failed(_)) {
                row.status.add_css_class("error-text");
            } else {
                row.status.remove_css_class("error-text");
            }
            row.progress.set_visible(progress.is_some());
            if let Some(fraction) = progress {
                row.progress.set_fraction(fraction);
            }
            row.open
                .set_visible(file.state == FileState::Done && file.path.is_some());
            row.error
                .set_visible(matches!(file.state, FileState::Failed(_)));
        }

        let total = transfer.total_bytes();
        let done = transfer.done_bytes();
        let end = transfer.ended.unwrap_or_else(Instant::now);
        let elapsed = end.duration_since(transfer.started);
        self.total.set_fraction(if total == 0 {
            if transfer.phase == Phase::Finished {
                1.0
            } else {
                0.0
            }
        } else {
            done as f64 / total as f64
        });
        let mut stats = vec![
            tr_args(
                "progressPage.total.count",
                &[
                    ("curr", &transfer.finished_files().to_string()),
                    ("n", &transfer.counted_files().to_string()),
                ],
            ),
            tr_args(
                "progressPage.total.size",
                &[
                    ("curr", &util::format_bytes(done)),
                    ("n", &util::format_bytes(total)),
                ],
            ),
        ];
        // While it runs, the title counts down; afterwards it tells how long
        // the transfer took.
        let mut time = elapsed;
        if transfer.phase == Phase::Running {
            let speed = transfer.speed.update(done);
            stats.push(tr_args(
                "progressPage.total.speed",
                &[("speed", &util::format_bytes(speed as u64))],
            ));
            if speed > 1.0 && total > done {
                time = std::time::Duration::from_secs_f64((total - done) as f64 / speed);
            }
        }
        self.total_title.set_text(&tr_args(
            "progressPage.total.title.sending",
            &[("time", &util::format_duration(time))],
        ));
        self.stats.set_text(&stats.join("    "));
        self.stats.set_visible(self.advanced.get());
        if let Some(text) = self
            .advanced_button
            .child()
            .and_then(|content| content.last_child())
            .and_downcast::<gtk::Label>()
        {
            text.set_text(&match self.advanced.get() {
                true => tr("general.hide"),
                false => tr("general.advanced"),
            });
        }

        let active = transfer.is_active();
        self.cancel.set_visible(active);
        self.done.set_visible(!active);
        self.open_folder
            .set_visible(transfer.direction == Direction::Receive && transfer.finished_files() > 0);
    }
}
