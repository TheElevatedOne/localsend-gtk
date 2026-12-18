//! The progress page of one transfer (sending or receiving).

use super::App;
use super::transfer::{Direction, FileState, Phase};
use super::widgets::{self, label, label_with};
use crate::util;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Weak;
use std::time::Instant;

struct FileRow {
    status: gtk::Label,
    progress: gtk::ProgressBar,
    open: gtk::Button,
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
    cancel: gtk::Button,
    done: gtk::Button,
    open_folder: gtk::Button,
}

impl ProgressPage {
    pub fn new(app: &Weak<App>) -> Self {
        let root = widgets::vbox(8);
        root.add_css_class("page");
        let (header, back, title) = widgets::page_header("Sending files");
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

        let total_title = label_with("Total progress", &["section-title"]);
        root.append(&total_title);
        let total = gtk::ProgressBar::new();
        root.append(&total);
        let stats = label_with("", &["dim-label"]);
        root.append(&stats);

        let buttons = widgets::hbox(8);
        buttons.set_halign(gtk::Align::End);
        buttons.set_margin_top(6);
        let open_folder = widgets::text_button("folder-open-symbolic", "Open folder");
        let cancel = widgets::text_button("process-stop-symbolic", "Cancel");
        cancel.add_css_class("destructive-action");
        let done = widgets::text_button("object-select-symbolic", "Done");
        done.add_css_class("suggested-action");
        buttons.append(&open_folder);
        buttons.append(&cancel);
        buttons.append(&done);
        root.append(&buttons);

        open_folder.connect_clicked({
            let app = app.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    let dir = app.settings.borrow().destination_dir();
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
                    "Cancel files transfer",
                    "Do you really want to cancel the files transfer?",
                    "Cancel transfer",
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
                let open = widgets::icon_button("document-open-symbolic", "Open file");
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
                row.append(&line);
                let progress = gtk::ProgressBar::new();
                progress.set_visible(false);
                row.append(&progress);
                self.files.append(&row);
                rows.push(FileRow {
                    status,
                    progress,
                    open,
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
            self.title.set_text("Transfer");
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
        self.title.set_text(match transfer.direction {
            Direction::Send => "Sending files",
            Direction::Receive => "Receiving files",
        });
        self.peer.set_text(&match transfer.direction {
            Direction::Send => format!("To {}", transfer.peer_alias),
            Direction::Receive => format!("From {}", transfer.peer_alias),
        });
        let phase = match &transfer.phase {
            Phase::Preparing(text) => text.clone(),
            Phase::Waiting => "Waiting for response…".to_string(),
            Phase::Running => String::new(),
            Phase::Finished if transfer.is_message => "Message sent".to_string(),
            Phase::Finished => "Finished".to_string(),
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
                FileState::Queued => ("Queue".to_string(), None),
                FileState::Running => {
                    let fraction = file.done_bytes() as f64 / file.size.max(1) as f64;
                    (format!("{:.0} %", fraction * 100.0), Some(fraction))
                }
                FileState::Done => ("Done".to_string(), None),
                FileState::Skipped => ("Skipped".to_string(), None),
                FileState::Canceled => ("Canceled".to_string(), None),
                FileState::Failed(error) => (format!("Error: {error}"), None),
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
        }

        let total = transfer.total_bytes();
        let done = transfer.done_bytes();
        let end = transfer.ended.unwrap_or_else(Instant::now);
        let elapsed = end.duration_since(transfer.started);
        self.total_title.set_text(&format!(
            "Total progress ({})",
            util::format_duration(elapsed)
        ));
        self.total.set_fraction(if total == 0 {
            if transfer.phase == Phase::Finished {
                1.0
            } else {
                0.0
            }
        } else {
            done as f64 / total as f64
        });
        let mut stats = format!(
            "Files: {} / {}    Size: {} / {}",
            transfer.finished_files(),
            transfer.counted_files(),
            util::format_bytes(done),
            util::format_bytes(total)
        );
        if transfer.phase == Phase::Running {
            let speed = transfer.speed.update(done);
            stats.push_str(&format!(
                "    Speed: {}/s",
                util::format_bytes(speed as u64)
            ));
            if speed > 1.0 && total > done {
                let remaining = std::time::Duration::from_secs_f64((total - done) as f64 / speed);
                stats.push_str(&format!(
                    "    Remaining: {}",
                    util::format_duration(remaining)
                ));
            }
        }
        self.stats.set_text(&stats);

        let active = transfer.is_active();
        self.cancel.set_visible(active);
        self.done.set_visible(!active);
        self.open_folder
            .set_visible(transfer.direction == Direction::Receive && transfer.finished_files() > 0);
    }
}
