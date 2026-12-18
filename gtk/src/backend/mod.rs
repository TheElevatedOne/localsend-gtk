//! The network side. Everything here runs on the tokio runtime; results and
//! server events reach the GTK main loop through one [`BackendEvent`]
//! channel.
//!
//! The HTTP server and the discovery are owned by a single actor task, so
//! starts, restarts and stops never overlap.

pub mod files;
pub mod send;

use crate::identity::Identity;
use localsend::discovery::{
    DeviceIdentity, DiscoveryConfig, DiscoveryEvent, DiscoveryHandle, HttpChannel,
};
use localsend::http::server::v2::ServerEventV2;
use localsend::http::server::web::{WebConfig, WebDownloadConfig, WebDownloadEvent, WebMode};
use localsend::http::server::{ServerConfigV2, ServerHandle, TlsConfig, start_with_port};
use localsend::http::state::ClientInfo;
use localsend::model::discovery::{DeviceType, PROTOCOL_VERSION_V2, ProtocolType};
use localsend::model::transfer::FileDto;
use localsend::multicast::{DEFAULT_MULTICAST_GROUP_V6, MulticastDevice};
use localsend::util::interface::{InterfaceFilter, local_interface_addresses};
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, oneshot};

static RUNTIME: OnceLock<Runtime> = OnceLock::new();

/// The tokio runtime all network tasks run on.
pub fn runtime() -> &'static Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("localsend-net")
            .build()
            .expect("could not start the tokio runtime")
    })
}

/// Everything the network side reports to the UI.
pub enum BackendEvent {
    ServerStarted {
        port: u16,
        https: bool,
        addresses: Vec<SocketAddr>,
    },
    ServerFailed(String),
    ServerStopped,
    /// The discovery (re)started: why multicast does not work, if it does not.
    Multicast(Option<String>),
    Server(ServerEventV2),
    Web(WebDownloadEvent),
    Discovery(DiscoveryEvent),
    ScanFinished,
    Send {
        transfer: u64,
        event: send::SendEvent,
    },
    /// A file of the receive session was saved (or failed).
    ReceiveFileResult {
        session_id: String,
        file_id: String,
        result: Result<(), String>,
    },
    Tray(crate::tray::TrayAction),
}

pub type EventTx = mpsc::UnboundedSender<BackendEvent>;

/// What the server and the discovery are started with.
#[derive(Clone)]
pub struct NetConfig {
    pub identity_fingerprint: String,
    pub alias: String,
    pub port: u16,
    pub https: bool,
    pub pin: Option<String>,
    pub device_type: DeviceType,
    pub device_model: String,
    pub multicast_group: Ipv4Addr,
    pub interface_filter: (Option<Vec<String>>, Option<Vec<String>>),
    pub discovery_timeout: Duration,
    pub verify_checksums: bool,
}

impl NetConfig {
    fn protocol(&self) -> ProtocolType {
        match self.https {
            true => ProtocolType::Https,
            false => ProtocolType::Http,
        }
    }

    /// Whether a discovery started with `self` can be kept for `other`.
    fn same_discovery(&self, other: &NetConfig) -> bool {
        self.identity_fingerprint == other.identity_fingerprint
            && self.alias == other.alias
            && self.port == other.port
            && self.https == other.https
            && self.device_type == other.device_type
            && self.device_model == other.device_model
            && self.multicast_group == other.multicast_group
            && self.interface_filter == other.interface_filter
            && self.discovery_timeout == other.discovery_timeout
    }

    pub fn interface_filter(&self) -> InterfaceFilter {
        InterfaceFilter {
            whitelist: self.interface_filter.0.clone(),
            blacklist: self.interface_filter.1.clone(),
        }
    }

    fn client_info(&self) -> ClientInfo {
        ClientInfo {
            alias: self.alias.clone(),
            version: PROTOCOL_VERSION_V2.to_string(),
            device_model: Some(self.device_model.clone()),
            device_type: Some(self.device_type.clone()),
            token: self.identity_fingerprint.clone(),
        }
    }

    pub fn multicast_device(&self) -> MulticastDevice {
        MulticastDevice {
            alias: self.alias.clone(),
            version: PROTOCOL_VERSION_V2.to_string(),
            device_model: Some(self.device_model.clone()),
            device_type: Some(self.device_type.clone()),
            fingerprint: self.identity_fingerprint.clone(),
            port: self.port,
            protocol: self.protocol(),
            download: false,
        }
    }
}

/// The web page served next to the protocol endpoints.
#[derive(Clone, Default)]
pub enum WebShare {
    #[default]
    Off,
    /// "Share via link": browsers download these files.
    Download {
        files: HashMap<String, FileDto>,
        pin: Option<String>,
    },
    /// "Receive via link": browsers upload through the v2 endpoints.
    Upload,
}

enum Command {
    Start {
        identity: Identity,
        config: Box<NetConfig>,
        web: WebShare,
        done: Option<oneshot::Sender<()>>,
    },
    Scan {
        known: Vec<HttpChannel>,
    },
    /// Rebinds the multicast sockets after they failed.
    RestartDiscovery,
    Stop {
        done: oneshot::Sender<()>,
    },
}

/// The UI's handle on the network actor.
pub struct Network {
    commands: mpsc::UnboundedSender<Command>,
    server: Arc<Mutex<Option<Arc<ServerHandle>>>>,
    discovery: Arc<Mutex<Option<Arc<DiscoveryHandle>>>>,
}

impl Network {
    pub fn new(events: EventTx) -> Self {
        let (commands, commands_rx) = mpsc::unbounded_channel();
        let server = Arc::new(Mutex::new(None));
        let discovery = Arc::new(Mutex::new(None));
        runtime().spawn(run(commands_rx, server.clone(), discovery.clone(), events));
        Self {
            commands,
            server,
            discovery,
        }
    }

    /// (Re)starts the server with `config` and `web`; the discovery is only
    /// restarted when the parts of `config` it uses changed.
    pub fn start(&self, identity: &Identity, config: NetConfig, web: WebShare) {
        let _ = self.commands.send(Command::Start {
            identity: identity.clone(),
            config: Box::new(config),
            web,
            done: None,
        });
    }

    /// Announces this device, probes `known` and scans the local subnets
    /// when nothing answered; ends with [`BackendEvent::ScanFinished`].
    pub fn scan(&self, known: Vec<HttpChannel>) {
        let _ = self.commands.send(Command::Scan { known });
    }

    /// Restarts the discovery only, with what it was started with.
    pub fn restart_discovery(&self) {
        let _ = self.commands.send(Command::RestartDiscovery);
    }

    /// Stops the server and the discovery; resolves once the ports are free.
    pub fn stop(&self) -> oneshot::Receiver<()> {
        let (done, done_rx) = oneshot::channel();
        let _ = self.commands.send(Command::Stop { done });
        done_rx
    }

    pub fn server(&self) -> Option<Arc<ServerHandle>> {
        self.server.lock().unwrap().clone()
    }

    pub fn discovery(&self) -> Option<Arc<DiscoveryHandle>> {
        self.discovery.lock().unwrap().clone()
    }
}

struct Running<H> {
    handle: Arc<H>,
    stop_tx: oneshot::Sender<()>,
}

async fn run(
    mut commands: mpsc::UnboundedReceiver<Command>,
    server_slot: Arc<Mutex<Option<Arc<ServerHandle>>>>,
    discovery_slot: Arc<Mutex<Option<Arc<DiscoveryHandle>>>>,
    events: EventTx,
) {
    // One channel of each kind for the whole run: the forwarders survive
    // server and discovery restarts.
    let (server_tx, mut server_rx) = mpsc::channel::<ServerEventV2>(32);
    let (web_tx, mut web_rx) = mpsc::channel::<WebDownloadEvent>(32);
    let (discovery_tx, mut discovery_rx) = mpsc::channel::<DiscoveryEvent>(64);
    tokio::spawn({
        let events = events.clone();
        async move {
            while let Some(event) = server_rx.recv().await {
                let _ = events.send(BackendEvent::Server(event));
            }
        }
    });
    tokio::spawn({
        let events = events.clone();
        async move {
            while let Some(event) = web_rx.recv().await {
                let _ = events.send(BackendEvent::Web(event));
            }
        }
    });
    tokio::spawn({
        let events = events.clone();
        async move {
            while let Some(event) = discovery_rx.recv().await {
                let _ = events.send(BackendEvent::Discovery(event));
            }
        }
    });

    let mut server: Option<Running<ServerHandle>> = None;
    let mut discovery: Option<(Running<DiscoveryHandle>, NetConfig, Identity)> = None;

    while let Some(command) = commands.recv().await {
        match command {
            Command::Start {
                identity,
                config,
                web,
                done,
            } => {
                if let Some(running) = server.take() {
                    *server_slot.lock().unwrap() = None;
                    stop_server(running).await;
                }

                let discovery_current = discovery
                    .as_ref()
                    .is_some_and(|(_, started, _)| started.same_discovery(&config));
                if !discovery_current {
                    if let Some((running, _, _)) = discovery.take() {
                        *discovery_slot.lock().unwrap() = None;
                        stop_discovery(running, Duration::from_secs(2)).await;
                    }
                    let running = start_discovery(&config, &identity, &discovery_tx, &events).await;
                    *discovery_slot.lock().unwrap() = Some(running.handle.clone());
                    discovery = Some((running, (*config).clone(), identity.clone()));
                }

                let mode = match web {
                    WebShare::Off => WebMode::Disabled,
                    WebShare::Upload => WebMode::Upload,
                    WebShare::Download { files, pin } => WebMode::Download(WebDownloadConfig {
                        files,
                        pin,
                        event_tx: web_tx.clone(),
                    }),
                };
                let tls = config.https.then(|| TlsConfig {
                    cert: identity.cert_pem.clone(),
                    private_key: identity.key_pem.clone(),
                });
                let (stop_tx, stop_rx) = oneshot::channel();
                let started = start_with_port(
                    config.port,
                    tls,
                    config.client_info(),
                    Some(ServerConfigV2 {
                        pin: config.pin.clone(),
                        verify_checksums: config.verify_checksums,
                        event_tx: server_tx.clone(),
                    }),
                    WebConfig {
                        mode,
                        ..WebConfig::default()
                    },
                    stop_rx,
                )
                .await;
                match started {
                    Ok(handle) => {
                        let handle = Arc::new(handle);
                        let _ = events.send(BackendEvent::ServerStarted {
                            port: handle.port(),
                            https: config.https,
                            addresses: handle.local_addresses(),
                        });
                        *server_slot.lock().unwrap() = Some(handle.clone());
                        server = Some(Running { handle, stop_tx });
                        if let Some((running, _, _)) = &discovery {
                            running.handle.set_answer_announcements(true);
                        }
                    }
                    Err(err) => {
                        let _ = events.send(BackendEvent::ServerFailed(format!("{err:#}")));
                        // Answering announcements would advertise a port
                        // nobody listens on.
                        if let Some((running, _, _)) = &discovery {
                            running.handle.set_answer_announcements(false);
                        }
                    }
                }
                if let Some(done) = done {
                    let _ = done.send(());
                }
            }
            Command::Scan { known } => {
                let Some((running, config, _)) = &discovery else {
                    let _ = events.send(BackendEvent::ScanFinished);
                    continue;
                };
                let handle = running.handle.clone();
                let interface_ips =
                    local_interface_addresses(&config.interface_filter()).unwrap_or_default();
                let port = config.port;
                let protocol = config.protocol();
                let events = events.clone();
                tokio::spawn(async move {
                    if let Err(err) = handle
                        .discover_staged(
                            known,
                            interface_ips,
                            port,
                            protocol,
                            Duration::from_secs(1),
                        )
                        .await
                    {
                        tracing::warn!("Discovery failed: {err}");
                    }
                    let _ = events.send(BackendEvent::ScanFinished);
                });
            }
            Command::RestartDiscovery => {
                let Some((running, config, identity)) = discovery.take() else {
                    continue;
                };
                *discovery_slot.lock().unwrap() = None;
                stop_discovery(running, Duration::from_secs(2)).await;
                let running = start_discovery(&config, &identity, &discovery_tx, &events).await;
                running.handle.set_answer_announcements(server.is_some());
                *discovery_slot.lock().unwrap() = Some(running.handle.clone());
                discovery = Some((running, config, identity));
            }
            Command::Stop { done } => {
                if let Some(running) = server.take() {
                    *server_slot.lock().unwrap() = None;
                    stop_server(running).await;
                    let _ = events.send(BackendEvent::ServerStopped);
                }
                if let Some((running, _, _)) = discovery.take() {
                    *discovery_slot.lock().unwrap() = None;
                    stop_discovery(running, Duration::from_secs(1)).await;
                }
                let _ = done.send(());
            }
        }
    }
}

async fn start_discovery(
    config: &NetConfig,
    identity: &Identity,
    discovery_tx: &mpsc::Sender<DiscoveryEvent>,
    events: &EventTx,
) -> Running<DiscoveryHandle> {
    let (stop_tx, stop_rx) = oneshot::channel();
    let handle = localsend::discovery::start(
        DiscoveryConfig {
            group: config.multicast_group,
            group_v6: Some(DEFAULT_MULTICAST_GROUP_V6),
            port: config.port,
            interface_filter: config.interface_filter(),
            device: config.multicast_device(),
            identity: DeviceIdentity {
                cert_pem: identity.cert_pem.clone(),
                private_key_pem: identity.key_pem.clone(),
            },
            timeout: config.discovery_timeout,
            event_tx: Some(discovery_tx.clone()),
        },
        stop_rx,
    )
    .await;
    let error = handle.multicast_error().map(|err| format!("{err:#}"));
    let _ = events.send(BackendEvent::Multicast(error));
    Running {
        handle: Arc::new(handle),
        stop_tx,
    }
}

async fn stop_discovery(running: Running<DiscoveryHandle>, patience: Duration) {
    let _ = running.stop_tx.send(());
    let _ = tokio::time::timeout(patience, running.handle.wait_stopped()).await;
}

async fn stop_server(running: Running<ServerHandle>) {
    let _ = running.stop_tx.send(());
    let _ = tokio::time::timeout(Duration::from_secs(3), running.handle.wait_stopped()).await;
}
