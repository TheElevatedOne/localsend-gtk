//! Device details: what is known about a nearby device, per direction of
//! each of its channels, and the log of its observations.

use super::App;
use super::widgets::{self, label, label_with};
use crate::i18n::{tr, tr_args};
use crate::util;
use gtk::prelude::*;
use localsend::discovery::{DeviceChannel, DeviceLogEvent, Outbound, StatefulDevice};
use std::rc::Weak;

pub struct DevicePage {
    pub root: gtk::Box,
    app: Weak<App>,
    content: gtk::Box,
}

fn channel_text(channel: &DeviceChannel) -> (String, String) {
    match channel {
        DeviceChannel::Http(http) => (
            util::protocol_name(http.protocol).to_string(),
            format!("{}:{}", http.host, http.port),
        ),
    }
}

/// One line of the device's log, in the words of the upstream app.
fn describe(event: &DeviceLogEvent) -> String {
    let with_channel = |key: &str, channel: &DeviceChannel| {
        let (protocol, host) = channel_text(channel);
        tr_args(key, &[("protocol", &protocol), ("host", &host)])
    };
    match event {
        DeviceLogEvent::Outbound { channel } => {
            with_channel("deviceDetailsPage.logs.outbound", channel)
        }
        DeviceLogEvent::OutboundFailed { channel, error } => {
            let (protocol, host) = channel_text(channel);
            tr_args(
                "deviceDetailsPage.logs.outboundFailed",
                &[("protocol", &protocol), ("host", &host), ("error", error)],
            )
        }
        DeviceLogEvent::Inbound { channel } => {
            with_channel("deviceDetailsPage.logs.inbound", channel)
        }
        DeviceLogEvent::MulticastInbound { ip } => tr_args(
            "deviceDetailsPage.logs.multicastInbound",
            &[("host", &ip.to_string())],
        ),
    }
}

fn outbound_text(outbound: &Outbound) -> String {
    match outbound {
        Outbound::Reachable(_) => tr("deviceDetailsPage.channels.works"),
        Outbound::Untested => tr("deviceDetailsPage.channels.notTested"),
        Outbound::Failed(_) => tr("deviceDetailsPage.channels.failed"),
    }
}

fn log_lines(device: &StatefulDevice) -> Vec<String> {
    device
        .logs
        .iter()
        .map(|log| {
            format!(
                "[{}] {}",
                util::format_time(util::unix_seconds(log.timestamp)),
                describe(&log.event)
            )
        })
        .collect()
}

impl DevicePage {
    pub fn new(app: &Weak<App>) -> Self {
        let (root, _, content) = widgets::sub_page(app, &tr("deviceDetailsPage.title"));
        content.set_spacing(10);
        Self {
            root,
            app: app.clone(),
            content,
        }
    }

    pub fn refresh(&self, app: &App) {
        widgets::clear(&self.content);
        let Some(fingerprint) = app
            .shown_device
            .borrow()
            .as_ref()
            .map(|d| d.device.fingerprint.clone())
        else {
            return;
        };
        // The latest state of the device; the last known one once it is gone.
        let current = app
            .devices()
            .into_iter()
            .find(|device| device.device.fingerprint == fingerprint);
        let gone = current.is_none();
        if let Some(current) = current {
            *app.shown_device.borrow_mut() = Some(current);
        }
        let Some(device) = app.shown_device.borrow().clone() else {
            return;
        };

        let buttons = widgets::hbox(8);
        let favorite = widgets::text_button(
            if app.is_favorite(&fingerprint) {
                "starred-symbolic"
            } else {
                "non-starred-symbolic"
            },
            &tr("deviceDetailsPage.favorite"),
        );
        favorite.connect_clicked({
            let app = self.app.clone();
            let device = device.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.toggle_favorite(&device);
                    app.ui().device_page.refresh(&app);
                }
            }
        });
        buttons.append(&favorite);
        let verify =
            widgets::text_button("security-high-symbolic", &tr("deviceDetailsPage.verify"));
        verify.connect_clicked({
            let app = self.app.clone();
            let fingerprint = fingerprint.clone();
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.show_verify(&fingerprint);
                }
            }
        });
        buttons.append(&verify);
        self.content.append(&buttons);
        if gone {
            self.content
                .append(&label_with(&tr("gtk.device.gone"), &["error-text"]));
        }

        let info = widgets::vbox(0);
        info.add_css_class("panel");
        let mut rows = vec![
            (
                tr("deviceDetailsPage.info.name"),
                util::single_line(&device.device.alias),
            ),
            (
                tr("deviceDetailsPage.info.version"),
                tr_args(
                    "deviceDetailsPage.info.protocol",
                    &[("version", &device.device.version)],
                ),
            ),
        ];
        if let Some(model) = &device.device.device_model {
            rows.push((
                tr("settingsTab.network.deviceModel"),
                util::single_line(model),
            ));
        }
        rows.push((tr("gtk.device.fingerprint"), fingerprint.clone()));
        for (name, value) in rows {
            let value = label_with(&value, &["dim-label"]);
            value.set_selectable(true);
            value.set_xalign(1.0);
            value.set_max_width_chars(40);
            value.set_wrap_mode(gtk::pango::WrapMode::Char);
            info.append(&widgets::row(&name, None, &value));
        }
        self.content.append(&info);

        // Channels: the summary per direction, then every channel.
        let mut channels: Vec<_> = device.channels.iter().collect();
        channels.sort_by_key(|(channel, _)| channel_text(channel));
        if !channels.is_empty() {
            self.content.append(&label_with(
                &tr("deviceDetailsPage.channels.title"),
                &["section-title"],
            ));
            let outgoing = if channels
                .iter()
                .any(|(_, state)| matches!(state.outbound, Outbound::Reachable(_)))
            {
                tr("deviceDetailsPage.channels.works")
            } else if channels
                .iter()
                .any(|(_, state)| matches!(state.outbound, Outbound::Failed(_)))
            {
                tr("deviceDetailsPage.channels.failed")
            } else {
                tr("deviceDetailsPage.channels.notTested")
            };
            let incoming = match channels.iter().any(|(_, state)| state.inbound.is_some()) {
                true => tr("deviceDetailsPage.channels.works"),
                false => tr("deviceDetailsPage.channels.notSeen"),
            };
            let alias = util::single_line(&device.device.alias);
            let you = tr("deviceDetailsPage.channels.you");
            let card = widgets::vbox(4);
            card.add_css_class("card");
            card.append(&label(&format!(
                "{you} → {alias}   {}: {outgoing}",
                tr("deviceDetailsPage.channels.outgoing")
            )));
            card.append(&label(&format!(
                "{you} ← {alias}   {}: {incoming}",
                tr("deviceDetailsPage.channels.incoming")
            )));
            self.content.append(&card);

            let list = widgets::vbox(0);
            list.add_css_class("panel");
            for (channel, state) in channels {
                let (protocol, host) = channel_text(channel);
                let incoming = match state.inbound {
                    Some(_) => tr("deviceDetailsPage.channels.works"),
                    None => tr("deviceDetailsPage.channels.notSeen"),
                };
                let status = label_with(
                    &format!(
                        "{}: {}\n{}: {incoming}",
                        tr("deviceDetailsPage.channels.outgoing"),
                        outbound_text(&state.outbound),
                        tr("deviceDetailsPage.channels.incoming"),
                    ),
                    &["dim-label", "caption"],
                );
                status.set_xalign(1.0);
                status.set_justify(gtk::Justification::Right);
                list.append(&widgets::row(&host, Some(&protocol), &status));
            }
            self.content.append(&list);
        }

        // Logs
        let header = widgets::hbox(8);
        let title = label_with(&tr("deviceDetailsPage.logs.title"), &["section-title"]);
        title.set_hexpand(true);
        header.append(&title);
        let lines = log_lines(&device);
        let copy = widgets::icon_button("edit-copy-symbolic", &tr("general.copy"));
        copy.set_sensitive(!lines.is_empty());
        copy.connect_clicked({
            let app = self.app.clone();
            let text = lines.join("\n");
            move |_| {
                if let Some(app) = app.upgrade() {
                    app.copy(&text);
                }
            }
        });
        header.append(&copy);
        self.content.append(&header);
        if lines.is_empty() {
            self.content.append(&label_with(
                &tr("deviceDetailsPage.logs.empty"),
                &["dim-label"],
            ));
        }
        for line in lines.iter().rev() {
            let text = label_with(line, &["caption"]);
            text.set_selectable(true);
            self.content.append(&text);
        }
    }
}
