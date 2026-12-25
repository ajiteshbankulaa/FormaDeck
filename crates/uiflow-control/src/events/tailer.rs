//! JSONL session log records and a polling tailer that converts new records
//! into normalized [`Event`] values.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{mpsc, watch};
use uiflow_core::{CoreResult, Event, EventSeverity};

use crate::util::{now_rfc3339, random_hex};

/// One line in a PTY session JSONL log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub session_id: String,
    pub timestamp_rfc3339: String,
    pub kind: String,
    pub payload: Value,
}

/// Append a single JSONL record to `path` (creating parent directories).
pub fn append_session_record(path: &Path, record: &SessionRecord) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{}", serde_json::to_string(record)?)?;
    file.flush()?;
    Ok(())
}

/// Polling JSONL tailer. Keeps a byte offset and a partial-line buffer so
/// lines split across reads are returned only when complete.
#[derive(Debug, Clone)]
pub struct JsonlSessionTailer {
    path: PathBuf,
    offset: u64,
    session_filter: Option<String>,
    pending: Vec<u8>,
}

impl JsonlSessionTailer {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            offset: 0,
            session_filter: None,
            pending: Vec::new(),
        }
    }

    /// Only return records whose `session_id` equals `session_id`.
    pub fn with_session_filter(mut self, session_id: impl Into<String>) -> Self {
        self.session_filter = Some(session_id.into());
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Bytes read from the file so far (including a buffered partial line).
    pub fn offset(&self) -> u64 {
        self.offset
    }

    /// Read complete newly appended records. An incomplete trailing line stays
    /// buffered until its newline arrives.
    pub fn poll(&mut self) -> CoreResult<Vec<SessionRecord>> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let mut file = File::open(&self.path)?;
        let len = file.metadata()?.len();
        if len < self.offset {
            // File was truncated or replaced: restart from the beginning.
            self.offset = 0;
            self.pending.clear();
        }
        if len == self.offset {
            return Ok(Vec::new());
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)?;
        self.offset += buf.len() as u64;
        self.pending.extend_from_slice(&buf);

        let Some(last_newline) = self.pending.iter().rposition(|&b| b == b'\n') else {
            return Ok(Vec::new());
        };
        let complete: Vec<u8> = self.pending.drain(..=last_newline).collect();
        let mut records = Vec::new();
        for line in String::from_utf8_lossy(&complete).lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let record: SessionRecord = match serde_json::from_str(line) {
                Ok(record) => record,
                Err(err) => {
                    tracing::warn!("skipping malformed session log line: {err}");
                    continue;
                }
            };
            if self
                .session_filter
                .as_deref()
                .is_none_or(|filter| filter == record.session_id)
            {
                records.push(record);
            }
        }
        Ok(records)
    }

    /// Poll at `interval` and forward normalized events until `shutdown` flips
    /// to `true` or the receiver is dropped.
    pub async fn run(
        &mut self,
        tx: mpsc::Sender<Event>,
        interval: Duration,
        mut shutdown: watch::Receiver<bool>,
    ) -> CoreResult<()> {
        loop {
            if *shutdown.borrow() {
                break;
            }
            for record in self.poll()? {
                if tx.send(record_to_event(&record)).await.is_err() {
                    return Ok(());
                }
            }
            tokio::select! {
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        break;
                    }
                }
                _ = tokio::time::sleep(interval) => {}
            }
        }
        Ok(())
    }
}

/// Convert a session log record into a normalized workspace [`Event`].
pub fn record_to_event(record: &SessionRecord) -> Event {
    let kind = match record.kind.as_str() {
        "session.start" => "session.started".to_string(),
        "session.end" => "session.ended".to_string(),
        "terminal.signal" => record
            .payload
            .get("signal")
            .and_then(|signal| signal.get("signal"))
            .and_then(Value::as_str)
            .map(|signal| format!("terminal.{signal}"))
            .unwrap_or_else(|| "terminal.signal".to_string()),
        other => other.to_string(),
    };
    let failed_exit = record
        .payload
        .get("exit_code")
        .and_then(Value::as_i64)
        .is_some_and(|code| code != 0)
        || record
            .payload
            .get("signal")
            .and_then(|signal| signal.get("exit_code"))
            .and_then(Value::as_i64)
            .is_some_and(|code| code != 0);
    let severity = if failed_exit {
        EventSeverity::Error
    } else {
        EventSeverity::Info
    };
    Event {
        id: format!("evt-{}", random_hex(8)),
        kind,
        source: format!("pty:{}", record.session_id),
        severity,
        timestamp_rfc3339: if record.timestamp_rfc3339.trim().is_empty() {
            now_rfc3339()
        } else {
            record.timestamp_rfc3339.clone()
        },
        payload: json!({
            "session_id": record.session_id,
            "record_kind": record.kind,
            "detail": record.payload
        }),
    }
}
