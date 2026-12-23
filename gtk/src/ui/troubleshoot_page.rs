//! Troubleshoot: the common problems and what to do about them.

use super::App;
use super::widgets::{self, label, label_with};
use crate::i18n::{tr, tr_args};
use gtk::prelude::*;
use std::rc::Weak;

pub struct TroubleshootPage {
    pub root: gtk::Box,
    app: Weak<App>,
    firewall: gtk::Box,
}

fn card(symptom: &str) -> gtk::Box {
    let card = widgets::vbox(8);
    card.add_css_class("card");
    card.set_margin_top(6);
    card.append(&label_with(symptom, &["section-title"]));
    card
}

fn solution(card: &gtk::Box, text: &str) {
    let line = label(&format!("{} {text}", tr("troubleshootPage.solution")));
    card.append(&line);
}

impl TroubleshootPage {
    pub fn new(app: &Weak<App>) -> Self {
        let (root, _, content) = widgets::sub_page(app, &tr("troubleshootPage.title"));
        content.append(&label(&tr("troubleshootPage.subTitle")));

        let firewall = card(&tr("troubleshootPage.firewall.symptom"));
        content.append(&firewall);

        let discovery = card(&tr("troubleshootPage.noDiscovery.symptom"));
        solution(&discovery, &tr("troubleshootPage.noDiscovery.solution"));
        content.append(&discovery);

        let connection = card(&tr("troubleshootPage.noConnection.symptom"));
        solution(&connection, &tr("troubleshootPage.noConnection.solution"));
        content.append(&connection);

        Self {
            root,
            app: app.clone(),
            firewall,
        }
    }

    /// The firewall card names the port of the settings.
    pub fn refresh(&self, app: &App) {
        while let Some(child) = self.firewall.first_child().and_then(|c| c.next_sibling()) {
            self.firewall.remove(&child);
        }
        let port = app.settings.borrow().port.to_string();
        solution(
            &self.firewall,
            &tr_args("troubleshootPage.firewall.solution", &[("port", &port)]),
        );
        self.firewall.append(&label_with(
            &tr("gtk.troubleshoot.commands"),
            &["dim-label"],
        ));
        // Shown to copy: the app does not change the firewall itself.
        for command in [
            format!("sudo ufw allow {port}/tcp && sudo ufw allow {port}/udp"),
            format!(
                "sudo firewall-cmd --permanent --add-port={port}/tcp --add-port={port}/udp && sudo firewall-cmd --reload"
            ),
        ] {
            let line = widgets::hbox(8);
            let text = label_with(&command, &["monospace"]);
            text.set_selectable(true);
            text.set_hexpand(true);
            line.append(&text);
            let copy = widgets::icon_button("edit-copy-symbolic", &tr("general.copy"));
            copy.connect_clicked({
                let app = self.app.clone();
                move |_| {
                    if let Some(app) = app.upgrade() {
                        app.copy(&command);
                    }
                }
            });
            line.append(&copy);
            self.firewall.append(&line);
        }
    }
}
