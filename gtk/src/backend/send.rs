//! One outgoing transfer: prepare-upload (asking for a PIN when the receiver
//! wants one), then one upload request per accepted file.

use super::files::{FileSource, Offer};
use super::{BackendEvent, EventTx, runtime};
use crate::identity::Identity;
use crate::util;
use bytes::Bytes;
use futures_util::StreamExt;
use localsend::discovery::{DeviceChannel, DiscoveryHandle, HttpChannel};
use localsend::http::client::ClientError;
use localsend::http::client::v2::LsHttpClientV2;
use localsend::http::dto_v2::{PrepareUploadRequestDtoV2, RegisterDtoV2};
use localsend::model::discovery::ProtocolType;
use localsend::model::transfer::FileContent;
use localsend::reqwest;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

/// Where a transfer goes.
#[derive(Clone, Debug)]
pub struct SendTarget {
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub protocol: ProtocolType,
    /// Expected certificate fingerprint; empty when unknown (HTTP).
    pub fingerprint: String,
}

/// Cancellation state of a send, shared between the UI and the send task.
#[derive(Clone)]
pub struct SendCancel {
    pub token: CancellationToken,
    /// Set (before triggering `token`) when the receiver cancelled; only a
    /// local cancellation still has to notify the receiver.
    pub by_peer: Arc<AtomicBool>,
}

impl SendCancel {
    pub fn new() -> Self {
        Self {
            token: CancellationToken::new(),
            by_peer: Arc::new(AtomicBool::new(false)),
        }
    }
}

#[derive(Debug)]
pub enum SendOutcome {
    Sent,
    MessageSent,
    Declined,
    Busy,
    TooManyAttempts,
    Cancelled,
    CancelledByPeer,
    Failed(String),
}

pub enum SendEvent {
    Hashing {
        done: usize,
        total: usize,
    },
    /// The request is out; the receiver decides.
    Waiting,
    /// The receiver wants a PIN. Answer `None` to give up.
    PinRequired {
        invalid: bool,
        reply: oneshot::Sender<Option<String>>,
    },
    Accepted {
        session_id: String,
        file_ids: Vec<String>,
    },
    FileStarted(String),
    FileDone(String),
    FileFailed {
        file_id: String,
        error: String,
    },
    Finished(SendOutcome),
}

pub struct SendJob {
    pub transfer: u64,
    pub identity: Identity,
    pub register: RegisterDtoV2,
    pub target: SendTarget,
    pub offer: Offer,
    /// Told whether the target answered, so the device's addresses are
    /// ranked by it.
    pub discovery: Option<Arc<DiscoveryHandle>>,
    pub create_checksums: bool,
    /// Bytes sent per file ID, read by the UI.
    pub progress: HashMap<String, Arc<AtomicU64>>,
    pub cancel: SendCancel,
}

pub fn spawn(job: SendJob, events: EventTx) {
    runtime().spawn(async move {
        let transfer = job.transfer;
        let outcome = run(job, &events).await;
        let _ = events.send(BackendEvent::Send {
            transfer,
            event: SendEvent::Finished(outcome),
        });
    });
}

async fn run(mut job: SendJob, events: &EventTx) -> SendOutcome {
    let transfer = job.transfer;
    let emit = |event: SendEvent| {
        let _ = events.send(BackendEvent::Send { transfer, event });
    };
    let target = job.target.clone();
    let expected_fingerprint = match target.protocol {
        ProtocolType::Https if !target.fingerprint.is_empty() => Some(target.fingerprint.clone()),
        _ => None,
    };
    let client = match LsHttpClientV2::try_new(
        &job.identity.key_pem,
        &job.identity.cert_pem,
        expected_fingerprint,
        None,
    ) {
        Ok(client) => client,
        Err(err) => return SendOutcome::Failed(format!("Could not create the HTTP client: {err}")),
    };

    if job.create_checksums {
        let total = job.offer.order.len();
        for (index, file_id) in job.offer.order.clone().iter().enumerate() {
            emit(SendEvent::Hashing { done: index, total });
            let content = match &job.offer.sources[file_id] {
                FileSource::Path(path) => FileContent::Path(path.clone()),
                FileSource::Bytes(bytes) => {
                    if let Some(file) = job.offer.files.get_mut(file_id) {
                        file.sha256 = Some(localsend::crypto::hash::sha256_hex(bytes));
                    }
                    continue;
                }
            };
            match localsend::crypto::hash::sha256_file_content(content, &job.cancel.token, |_| {})
                .await
            {
                Ok(hash) => {
                    if let Some(file) = job.offer.files.get_mut(file_id) {
                        file.sha256 = Some(hash);
                    }
                }
                Err(_) if job.cancel.token.is_cancelled() => return SendOutcome::Cancelled,
                Err(err) => return SendOutcome::Failed(format!("Could not hash a file: {err}")),
            }
        }
    }

    let is_message = job.offer.is_message();
    let payload = PrepareUploadRequestDtoV2 {
        info: job.register.clone(),
        files: job.offer.files.clone(),
    };
    let mut pin: Option<String> = None;
    let mut asked = false;
    let mut dialed = false;
    let prepared = loop {
        emit(SendEvent::Waiting);
        let result = client
            .prepare_upload(
                target.protocol,
                &target.host,
                target.port,
                None,
                payload.clone(),
                pin.as_deref(),
                job.cancel.token.clone(),
            )
            .await;
        if !dialed && let Some(outcome) = channel_outcome(&result) {
            dialed = true;
            if let Some(discovery) = &job.discovery
                && !target.fingerprint.is_empty()
            {
                let channel = DeviceChannel::Http(HttpChannel {
                    host: target.host.clone(),
                    port: target.port,
                    protocol: target.protocol,
                });
                discovery.report_outbound(&target.fingerprint, channel, outcome);
            }
        }
        match result {
            Ok(prepared) => break prepared,
            Err(ClientError::Cancelled) => return SendOutcome::Cancelled,
            Err(ClientError::StatusCode(err)) if err.status == 401 => {
                let (reply, reply_rx) = oneshot::channel();
                emit(SendEvent::PinRequired {
                    invalid: asked,
                    reply,
                });
                asked = true;
                let answer = tokio::select! {
                    answer = reply_rx => answer.ok().flatten(),
                    _ = job.cancel.token.cancelled() => return SendOutcome::Cancelled,
                };
                match answer {
                    Some(entered) => pin = Some(entered),
                    None => return SendOutcome::Cancelled,
                }
            }
            Err(ClientError::StatusCode(err)) => {
                return match err.status {
                    403 => SendOutcome::Declined,
                    409 => SendOutcome::Busy,
                    429 => SendOutcome::TooManyAttempts,
                    status => SendOutcome::Failed(format!(
                        "The receiver answered with status {status}{}",
                        err.message
                            .map(|message| format!(": {}", util::single_line(&message)))
                            .unwrap_or_default()
                    )),
                };
            }
            Err(err) => return SendOutcome::Failed(describe(&err)),
        }
    };

    let Some(response) = prepared.response else {
        // 204: nothing to transfer. For a message that is the success case.
        return match is_message {
            true => SendOutcome::MessageSent,
            false => SendOutcome::Declined,
        };
    };
    if response.session_id.is_empty()
        || response.files.is_empty()
        || response
            .files
            .iter()
            .any(|(id, token)| !job.offer.files.contains_key(id) || token.is_empty())
    {
        return SendOutcome::Failed("Invalid answer from the receiver".to_string());
    }

    let file_ids: Vec<String> = job
        .offer
        .order
        .iter()
        .filter(|id| response.files.contains_key(*id))
        .cloned()
        .collect();
    emit(SendEvent::Accepted {
        session_id: response.session_id.clone(),
        file_ids: file_ids.clone(),
    });

    let mut failed = 0usize;
    for file_id in &file_ids {
        let token = &response.files[file_id];
        let content = match job.offer.sources.remove(file_id) {
            Some(FileSource::Path(path)) => FileContent::Path(path),
            Some(FileSource::Bytes(bytes)) => {
                let (tx, rx) = mpsc::channel(1);
                let _ = tx.try_send(bytes);
                FileContent::Stream(rx)
            }
            None => continue,
        };
        let progress = job.progress.get(file_id).cloned().unwrap_or_default();
        emit(SendEvent::FileStarted(file_id.clone()));
        let body = upload_body(content, progress);
        let result = client
            .upload(
                target.protocol,
                &target.host,
                target.port,
                None,
                &response.session_id,
                file_id,
                token,
                body,
                job.cancel.token.clone(),
            )
            .await;
        match result {
            Ok(()) => emit(SendEvent::FileDone(file_id.clone())),
            Err(ClientError::Cancelled) => {
                if job.cancel.by_peer.load(Ordering::Relaxed) {
                    return SendOutcome::CancelledByPeer;
                }
                // Cancelled here: the receiver does not know yet.
                let _ = client
                    .cancel(
                        target.protocol,
                        &target.host,
                        target.port,
                        &response.session_id,
                    )
                    .await;
                return SendOutcome::Cancelled;
            }
            // The receiver cancelled the session (its cancel notice may
            // still be on the way).
            Err(ClientError::StatusCode(err)) if err.status == 409 => {
                return SendOutcome::CancelledByPeer;
            }
            Err(err) => {
                failed += 1;
                emit(SendEvent::FileFailed {
                    file_id: file_id.clone(),
                    error: describe(&err),
                });
                if job.cancel.by_peer.load(Ordering::Relaxed) {
                    return SendOutcome::CancelledByPeer;
                }
            }
        }
    }

    match failed {
        0 if is_message => SendOutcome::MessageSent,
        0 => SendOutcome::Sent,
        n => SendOutcome::Failed(format!("{n} of {} files failed", file_ids.len())),
    }
}

/// A streaming request body reporting the bytes of this file sent so far.
fn upload_body(content: FileContent, progress: Arc<AtomicU64>) -> reqwest::Body {
    let mut sent = 0u64;
    let stream = content.into_stream().map(move |chunk| {
        let chunk = chunk?;
        sent += chunk.len() as u64;
        progress.store(sent, Ordering::Relaxed);
        Ok::<Bytes, anyhow::Error>(chunk)
    });
    reqwest::Body::wrap_stream(stream)
}

/// Tells a sender that this device cancelled the receive session (best
/// effort: without it the sender only notices through failing uploads).
pub fn notify_receive_cancelled(identity: Identity, target: SendTarget, session_id: String) {
    runtime().spawn(async move {
        let expected = match target.protocol {
            ProtocolType::Https if !target.fingerprint.is_empty() => {
                Some(target.fingerprint.clone())
            }
            _ => None,
        };
        let Ok(client) = LsHttpClientV2::try_new(
            &identity.key_pem,
            &identity.cert_pem,
            expected,
            Some(std::time::Duration::from_secs(5)),
        ) else {
            return;
        };
        let _ = client
            .cancel(target.protocol, &target.host, target.port, &session_id)
            .await;
    });
}

/// What a request says about the address it was sent to: `Ok` when the
/// device answered (even with an error), `Err` when it could not be reached,
/// `None` when the request does not tell.
fn channel_outcome<T>(result: &Result<T, ClientError>) -> Option<Result<(), String>> {
    match result {
        Err(err) if err.is_unreachable() => Some(Err(err.to_string())),
        Ok(_) | Err(ClientError::StatusCode(_) | ClientError::Reqwest(_)) => Some(Ok(())),
        Err(_) => None,
    }
}

/// A client error for people: the core renders status errors as
/// `409;Some("…")`.
fn describe(err: &ClientError) -> String {
    match err {
        ClientError::StatusCode(err) => match &err.message {
            Some(message) if !message.is_empty() => {
                format!("{message} (HTTP {})", err.status)
            }
            _ => format!("HTTP {}", err.status),
        },
        err => err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::files::{Item, build_offer};
    use localsend::http::server::common::save::FileUploadTarget;
    use localsend::http::server::v2::{PrepareUploadDecisionV2, ServerEventV2};
    use localsend::http::server::web::WebConfig;
    use localsend::http::server::{ServerConfigV2, TlsConfig, start_with_port};
    use localsend::http::state::ClientInfo;
    use localsend::model::discovery::{DeviceType, PROTOCOL_VERSION_V2};
    use std::path::{Path, PathBuf};

    fn new_identity() -> Identity {
        let cert = localsend::crypto::cert::generate_self_signed().unwrap();
        Identity {
            fingerprint: cert.fingerprint,
            cert_pem: cert.certificate_pem,
            key_pem: cert.private_key_pem,
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("localsend-gtk-send-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A receiver like the app with Quick Save: accepts everything and saves
    /// into `dir`. Returns its port and certificate fingerprint.
    async fn start_receiver(pin: Option<&str>, dir: &Path) -> (u16, String, oneshot::Sender<()>) {
        let identity = new_identity();
        let (event_tx, mut event_rx) = mpsc::channel::<ServerEventV2>(16);
        let (stop_tx, stop_rx) = oneshot::channel();
        let server = start_with_port(
            0,
            Some(TlsConfig {
                cert: identity.cert_pem.clone(),
                private_key: identity.key_pem.clone(),
            }),
            ClientInfo {
                alias: "Receiver".to_string(),
                version: PROTOCOL_VERSION_V2.to_string(),
                device_model: None,
                device_type: Some(DeviceType::Desktop),
                token: identity.fingerprint.clone(),
            },
            Some(ServerConfigV2 {
                pin: pin.map(str::to_string),
                verify_checksums: true,
                event_tx,
            }),
            WebConfig::default(),
            stop_rx,
        )
        .await
        .unwrap();
        let dir = dir.to_path_buf();
        tokio::spawn(async move {
            let mut results = Vec::new();
            while let Some(event) = event_rx.recv().await {
                match event {
                    ServerEventV2::PrepareUpload {
                        files, decision_tx, ..
                    } => {
                        let ids = files.keys().cloned().collect();
                        let _ = decision_tx.send(PrepareUploadDecisionV2::Accept(ids));
                    }
                    ServerEventV2::FileUpload {
                        file, target_tx, ..
                    } => {
                        let (result_tx, result_rx) = oneshot::channel();
                        results.push(result_rx);
                        let _ = target_tx.send(FileUploadTarget::Path {
                            path: dir.join(&file.file_name),
                            result_tx,
                            progress_tx: None,
                        });
                    }
                    _ => {}
                }
            }
        });
        (server.port(), identity.fingerprint, stop_tx)
    }

    /// Runs one send through [`spawn`], answering PIN requests from `pins`.
    fn send(
        port: u16,
        fingerprint: String,
        file: &Path,
        mut pins: Vec<&str>,
    ) -> (SendOutcome, usize) {
        let offer = build_offer(&[Item::Path(file.to_path_buf())]);
        let progress = offer
            .files
            .keys()
            .map(|id| (id.clone(), Arc::new(AtomicU64::new(0))))
            .collect();
        let identity = new_identity();
        let (events, mut events_rx) = mpsc::unbounded_channel();
        spawn(
            SendJob {
                transfer: 1,
                register: RegisterDtoV2 {
                    alias: "Sender".to_string(),
                    version: PROTOCOL_VERSION_V2.to_string(),
                    device_model: None,
                    device_type: Some(DeviceType::Desktop),
                    fingerprint: identity.fingerprint.clone(),
                    port: 1,
                    protocol: ProtocolType::Https,
                    download: false,
                },
                identity,
                target: SendTarget {
                    alias: "Receiver".to_string(),
                    host: "127.0.0.1".to_string(),
                    port,
                    protocol: ProtocolType::Https,
                    fingerprint,
                },
                offer,
                discovery: None,
                create_checksums: true,
                progress,
                cancel: SendCancel::new(),
            },
            events,
        );
        let mut asked = 0;
        loop {
            let Some(BackendEvent::Send { event, .. }) = events_rx.blocking_recv() else {
                panic!("the send task ended without reporting");
            };
            match event {
                SendEvent::PinRequired { reply, .. } => {
                    asked += 1;
                    let pin = (!pins.is_empty()).then(|| pins.remove(0).to_string());
                    let _ = reply.send(pin);
                }
                SendEvent::Finished(outcome) => return (outcome, asked),
                _ => {}
            }
        }
    }

    #[test]
    fn sends_a_file_with_checksum() {
        let dir = temp_dir("plain");
        let source = dir.join("source.bin");
        let content: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&source, &content).unwrap();
        let received = dir.join("received");
        std::fs::create_dir_all(&received).unwrap();

        let (port, fingerprint, stop) = runtime().block_on(start_receiver(None, &received));
        let (outcome, asked) = send(port, fingerprint, &source, Vec::new());
        assert!(matches!(outcome, SendOutcome::Sent), "{outcome:?}");
        assert_eq!(asked, 0);
        assert_eq!(std::fs::read(received.join("source.bin")).unwrap(), content);
        let _ = stop.send(());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn asks_again_after_a_wrong_pin() {
        let dir = temp_dir("pin");
        let source = dir.join("note.txt");
        std::fs::write(&source, "pin protected").unwrap();
        let received = dir.join("received");
        std::fs::create_dir_all(&received).unwrap();

        let (port, fingerprint, stop) = runtime().block_on(start_receiver(Some("1234"), &received));
        let (outcome, asked) = send(port, fingerprint.clone(), &source, vec!["0000", "1234"]);
        assert!(matches!(outcome, SendOutcome::Sent), "{outcome:?}");
        assert_eq!(asked, 2);
        assert_eq!(
            std::fs::read_to_string(received.join("note.txt")).unwrap(),
            "pin protected"
        );

        // Giving up at the PIN prompt cancels.
        let (outcome, _) = send(port, fingerprint, &source, Vec::new());
        assert!(matches!(outcome, SendOutcome::Cancelled), "{outcome:?}");
        let _ = stop.send(());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_a_receiver_with_another_certificate() {
        let dir = temp_dir("pinning");
        let source = dir.join("a.txt");
        std::fs::write(&source, "x").unwrap();
        let (port, _, stop) = runtime().block_on(start_receiver(None, &dir));
        let (outcome, _) = send(port, "00".repeat(32), &source, Vec::new());
        assert!(matches!(outcome, SendOutcome::Failed(_)), "{outcome:?}");
        let _ = stop.send(());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
