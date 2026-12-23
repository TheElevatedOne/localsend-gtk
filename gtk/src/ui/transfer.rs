//! A transfer as the progress page shows it, for both directions.

use crate::backend::send::{SendCancel, SendTarget};
use crate::util::SpeedMeter;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Direction {
    Send,
    Receive,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FileState {
    Queued,
    Running,
    Done,
    Skipped,
    /// Interrupted while it was being transferred.
    Canceled,
    Failed(String),
}

pub struct TransferFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub progress: Arc<AtomicU64>,
    pub state: FileState,
    /// Where a received file was saved.
    pub path: Option<PathBuf>,
    /// Receiving: the name the user chose instead of the sender's.
    pub save_as: Option<String>,
}

impl TransferFile {
    pub fn new(id: String, name: String, size: u64) -> Self {
        Self {
            id,
            name,
            size,
            progress: Arc::new(AtomicU64::new(0)),
            state: FileState::Queued,
            path: None,
            save_as: None,
        }
    }

    pub fn done_bytes(&self) -> u64 {
        match self.state {
            FileState::Done => self.size,
            FileState::Queued | FileState::Skipped => 0,
            FileState::Running | FileState::Canceled | FileState::Failed(_) => {
                self.progress.load(Ordering::Relaxed).min(self.size)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// Before the request is sent (e.g. hashing), with a status text.
    Preparing(String),
    /// The request is out, the receiver decides.
    Waiting,
    Running,
    Finished,
    /// Ended without success, with the reason shown to the user.
    Ended(String),
}

pub struct Transfer {
    pub id: u64,
    pub direction: Direction,
    pub peer_alias: String,
    pub peer_host: String,
    pub session_id: Option<String>,
    pub files: Vec<TransferFile>,
    /// Receiving: the folder chosen for this request instead of the usual one.
    pub destination: Option<PathBuf>,
    pub phase: Phase,
    pub started: Instant,
    pub ended: Option<Instant>,
    pub speed: SpeedMeter,
    /// Sending: cancels the send task.
    pub cancel: Option<SendCancel>,
    /// Receiving: where to tell the sender about a cancel.
    pub sender: Option<SendTarget>,
    /// Receiving: the server reported the end of the session.
    pub server_ended: Option<bool>,
    /// Sending a single text: shown as "message" instead of a file list.
    pub is_message: bool,
}

impl Transfer {
    pub fn total_bytes(&self) -> u64 {
        self.files
            .iter()
            .filter(|file| file.state != FileState::Skipped)
            .map(|file| file.size)
            .sum()
    }

    pub fn done_bytes(&self) -> u64 {
        self.files.iter().map(TransferFile::done_bytes).sum()
    }

    pub fn counted_files(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.state != FileState::Skipped)
            .count()
    }

    pub fn finished_files(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.state == FileState::Done)
            .count()
    }

    pub fn failed_files(&self) -> usize {
        self.files
            .iter()
            .filter(|file| matches!(file.state, FileState::Failed(_)))
            .count()
    }

    pub fn is_active(&self) -> bool {
        matches!(
            self.phase,
            Phase::Preparing(_) | Phase::Waiting | Phase::Running
        )
    }

    pub fn file_mut(&mut self, id: &str) -> Option<&mut TransferFile> {
        self.files.iter_mut().find(|file| file.id == id)
    }

    pub fn end(&mut self, phase: Phase) {
        if self.is_active() {
            self.phase = phase;
            self.ended = Some(Instant::now());
            for file in &mut self.files {
                match file.state {
                    FileState::Queued => file.state = FileState::Skipped,
                    FileState::Running => file.state = FileState::Canceled,
                    _ => {}
                }
            }
        }
    }
}
