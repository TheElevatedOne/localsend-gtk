//! Sample content for `--screenshot`, which runs without network.

use super::transfer::{Direction, FileState, Phase, Transfer, TransferFile};
use super::{App, Page, PendingReceive, ServerState, WebRequest, WebRequestState, WebState};
use crate::backend::files::FileSource;
use crate::backend::files::Item;
use crate::backend::send::SendTarget;
use crate::store::HistoryEntry;
use crate::util;
use localsend::discovery::{
    ChannelState, DeviceChannel, DeviceLog, DeviceLogEvent, DiscoveredDevice, HttpChannel,
    Outbound, StatefulDevice,
};
use localsend::http::dto_v2::RegisterDtoV2;
use localsend::http::server::PeerIp;
use localsend::model::discovery::{DeviceType, ProtocolType};
use localsend::model::transfer::FileDto;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::Ordering;

fn device(alias: &str, model: &str, device_type: DeviceType, host: &str) -> StatefulDevice {
    let channel = DeviceChannel::Http(HttpChannel {
        host: host.to_string(),
        port: 53317,
        protocol: ProtocolType::Https,
    });
    StatefulDevice {
        device: DiscoveredDevice {
            alias: alias.to_string(),
            version: "2.1".to_string(),
            device_model: Some(model.to_string()),
            device_type: Some(device_type),
            fingerprint: format!("DEMO-{alias}"),
            channel: channel.clone(),
            download: false,
        },
        confirmed: true,
        verified: true,
        channels: HashMap::from([(
            channel.clone(),
            ChannelState {
                outbound: Outbound::Reachable(std::time::SystemTime::now()),
                inbound: None,
            },
        )]),
        logs: vec![
            DeviceLog {
                timestamp: std::time::SystemTime::now(),
                event: DeviceLogEvent::MulticastInbound {
                    ip: PeerIp {
                        ip: host.parse().expect("an address"),
                        scope_id: None,
                    },
                },
            },
            DeviceLog {
                timestamp: std::time::SystemTime::now(),
                event: DeviceLogEvent::Outbound { channel },
            },
        ],
    }
}

/// The page names of `--screenshot` and `--self-test`.
pub const PAGES: [&str; 20] = [
    "receive",
    "send",
    "settings",
    "settings-general",
    "settings-receive",
    "settings-send",
    "settings-network",
    "settings-other",
    "interfaces",
    "history",
    "request",
    "options",
    "progress",
    "web",
    "about",
    "changelog",
    "device",
    "verify",
    "troubleshoot",
    "debug",
];

pub fn page_by_name(name: &str) -> Option<Page> {
    Some(match name {
        "receive" => Page::Receive,
        "send" => Page::Send,
        "settings" => Page::Settings,
        "history" => Page::History,
        "request" => Page::Request,
        "progress" => Page::Progress,
        "web" => Page::Web,
        "about" => Page::About,
        "settings-general" => Page::SettingsGeneral,
        "settings-receive" => Page::SettingsReceive,
        "settings-send" => Page::SettingsSend,
        "settings-network" => Page::SettingsNetwork,
        "settings-other" => Page::SettingsOther,
        "interfaces" => Page::Interfaces,
        "options" => Page::Options,
        "changelog" => Page::Changelog,
        "device" => Page::Device,
        "verify" => Page::Verify,
        "troubleshoot" => Page::Troubleshoot,
        "debug" => Page::Debug,
        "logs" => Page::Logs,
        _ => return None,
    })
}

pub fn fill(app: &Rc<App>, page: Page) {
    *app.demo_devices.borrow_mut() = vec![
        device("Smart Pear", "Samsung", DeviceType::Mobile, "192.168.1.23"),
        device(
            "Lovely Mango",
            "Windows",
            DeviceType::Desktop,
            "192.168.1.57",
        ),
        device("Wise Lemon", "iPad", DeviceType::Mobile, "192.168.1.80"),
    ];
    app.favorites
        .borrow_mut()
        .items
        .push(crate::store::Favorite {
            id: "demo".into(),
            fingerprint: "DEMO-Lovely Mango".into(),
            ip: "192.168.1.57".into(),
            port: 53317,
            alias: "Lovely Mango".into(),
            custom_alias: false,
        });
    let home = dirs::home_dir().unwrap_or_default();
    *app.selection.borrow_mut() = vec![
        Item::Path(home.join("Pictures/holiday.jpg")),
        Item::Path(home.join("Documents/report.pdf")),
        Item::Text("See you at 8!".to_string()),
    ];
    let now = crate::store::now_unix();
    for (index, (name, size, sender)) in [
        ("holiday.jpg", 3_200_000, "Smart Pear"),
        ("notes.txt", 2_400, "Wise Lemon"),
        ("song.flac", 31_000_000, "Lovely Mango"),
    ]
    .into_iter()
    .enumerate()
    {
        app.history.borrow_mut().push(HistoryEntry {
            id: format!("demo-{index}"),
            file_name: name.to_string(),
            path: Some(home.join("Downloads").join(name)),
            is_message: false,
            file_size: size,
            sender_alias: sender.to_string(),
            timestamp: now - 3600 * index as i64,
        });
    }

    match page {
        Page::Request | Page::Options => {
            let (decision_tx, _) = tokio::sync::oneshot::channel();
            let mut pending = PendingReceive {
                session_id: "demo".into(),
                alias: "Smart Pear".into(),
                info: RegisterDtoV2 {
                    alias: "Smart Pear".into(),
                    version: "2.1".into(),
                    device_model: Some("Samsung".into()),
                    device_type: Some(DeviceType::Mobile),
                    fingerprint: "DEMO".into(),
                    port: 53317,
                    protocol: ProtocolType::Https,
                    download: false,
                },
                sender: SendTarget {
                    alias: "Smart Pear".into(),
                    host: "192.168.1.23".into(),
                    port: 53317,
                    protocol: ProtocolType::Https,
                    fingerprint: "DEMO".into(),
                },
                files: ["IMG_2041.jpg", "IMG_2042.jpg", "VID_2043.mp4"]
                    .iter()
                    .enumerate()
                    .map(|(index, name)| FileDto {
                        id: index.to_string(),
                        file_name: name.to_string(),
                        size: 2_500_000 * (index as u64 + 1),
                        file_type: "image/jpeg".into(),
                        sha256: None,
                        preview: None,
                        metadata: None,
                    })
                    .collect(),
                names: HashMap::new(),
                destination: None,
                decision_tx,
            };
            pending.reset_names();
            pending.names.remove("1");
            pending.names.insert("2".into(), "Holiday video.mp4".into());
            *app.pending.borrow_mut() = Some(pending);
        }
        Page::Device => {
            *app.shown_device.borrow_mut() = app.demo_devices.borrow().first().cloned();
        }
        Page::Verify => {
            *app.verify_with.borrow_mut() = Some("DEMO-Smart Pear".into());
        }
        Page::Logs => {
            app.log(
                super::LogKind::Discovery,
                "Smart Pear (192.168.1.23)".into(),
            );
        }
        Page::Progress => {
            let mut files: Vec<TransferFile> = [
                ("holiday.jpg", 3_200_000u64),
                ("report.pdf", 820_000),
                ("Text", 13),
            ]
            .iter()
            .enumerate()
            .map(|(index, (name, size))| {
                TransferFile::new(index.to_string(), name.to_string(), *size)
            })
            .collect();
            files[0].state = FileState::Done;
            files[1].state = FileState::Running;
            files[1].progress.store(410_000, Ordering::Relaxed);
            app.transfers.borrow_mut().insert(
                1,
                Transfer {
                    id: 1,
                    direction: Direction::Send,
                    peer_alias: "Lovely Mango".into(),
                    peer_host: "192.168.1.57".into(),
                    session_id: None,
                    files,
                    destination: None,
                    phase: Phase::Running,
                    started: std::time::Instant::now() - std::time::Duration::from_secs(4),
                    ended: None,
                    speed: util::SpeedMeter::new(),
                    cancel: None,
                    sender: None,
                    server_ended: None,
                    is_message: false,
                },
            );
            app.shown_transfer.set(Some(1));
            app.ui().progress_page.rebuild(app);
        }
        Page::Web => {
            let files: HashMap<String, FileDto> = [
                ("a", "holiday.jpg", 3_200_000u64),
                ("b", "report.pdf", 820_000),
            ]
            .iter()
            .map(|(id, name, size)| {
                let file = FileDto {
                    id: id.to_string(),
                    file_name: name.to_string(),
                    size: *size,
                    file_type: "application/octet-stream".into(),
                    sha256: None,
                    preview: None,
                    metadata: None,
                };
                (id.to_string(), file)
            })
            .collect();
            let sources = files
                .keys()
                .map(|id| (id.clone(), FileSource::Path(home.join(id))))
                .collect();
            let (decision_tx, _) = tokio::sync::oneshot::channel();
            *app.web.borrow_mut() = WebState::Share {
                files,
                sources,
                pin: Some("482915".into()),
                requests: vec![
                    WebRequest {
                        session_id: "1".into(),
                        ip: "192.168.1.80".into(),
                        user_agent: Some("Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X)".into()),
                        state: WebRequestState::Accepted,
                    },
                    WebRequest {
                        session_id: "2".into(),
                        ip: "192.168.1.23".into(),
                        user_agent: Some("Mozilla/5.0 (Linux; Android 15)".into()),
                        state: WebRequestState::Pending(decision_tx),
                    },
                ],
            };
            *app.server.borrow_mut() = ServerState::Running {
                port: 53317,
                https: true,
                addresses: vec!["192.168.1.42:53317".parse().unwrap()],
            };
            app.ui().web_page.rebuild(app);
        }
        _ => {}
    }
    app.refresh_all();
    // A settings page is reached through the Settings tab.
    if matches!(
        page,
        Page::SettingsGeneral
            | Page::SettingsReceive
            | Page::SettingsSend
            | Page::SettingsNetwork
            | Page::SettingsOther
            | Page::Interfaces
            | Page::About
            | Page::Changelog
            | Page::Debug
            | Page::Logs
    ) {
        app.show_page(Page::Settings);
    } else if matches!(page, Page::Device | Page::Verify | Page::Troubleshoot) {
        app.show_page(Page::Send);
    }
    app.show_page(page);
}
