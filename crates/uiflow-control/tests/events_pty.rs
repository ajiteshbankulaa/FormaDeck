mod common;

use std::fs::OpenOptions;
use std::io::Write;
use std::time::Duration;

use serde_json::json;
use tokio::sync::{mpsc, watch};
use uiflow_control::events::{
    append_session_record, load_or_create_token, record_to_event, signal_to_event,
    JsonlSessionTailer, SessionRecord, TerminalPhase, TerminalSignal, TerminalStateMachine,
};
#[cfg(unix)]
use uiflow_control::{wrap_with_events, WrapOptions};
use uiflow_control::{EventServer, EventServerConfig};
use uiflow_core::EventSeverity;

fn auth_headers(token: &str) -> Vec<(String, String)> {
    vec![
        ("Authorization".to_string(), format!("Bearer {token}")),
        ("Content-Type".to_string(), "application/json".to_string()),
    ]
}

#[tokio::test]
async fn event_server_authenticates_caps_body_and_publishes_events() {
    let dir = common::TempDir::new("events-server");
    let token_path = dir.file("home/state/token");
    let config = EventServerConfig {
        bind_addr: "127.0.0.1:0".parse().expect("addr"),
        token: None,
        token_path: Some(token_path.clone()),
        ..EventServerConfig::default()
    };
    let server = EventServer::new(config).expect("event server");
    let token = server.token().to_string();
    assert_eq!(token.len(), 64);
    assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));
    let stored = std::fs::read_to_string(&token_path).expect("token file written");
    assert_eq!(stored.trim(), token);
    assert_eq!(server.token_path(), token_path.as_path());
    assert_eq!(server.max_body_bytes(), 65_536);
    assert_eq!(server.bind_addr().port(), 0);

    let handle = server.bind().await.expect("bind event server");
    let mut events = handle.bus().subscribe();

    let health = common::get_json(&format!("http://{}/health", handle.addr), None).await;
    assert_eq!(health.status, 200);
    assert_eq!(common::json_body(&health)["status"], "ok");

    // Missing or wrong bearer tokens are rejected.
    let no_auth = common::post_json(&handle.event_url(), None, &json!({"kind": "x"})).await;
    assert_eq!(no_auth.status, 401);
    let wrong = common::post_json(&handle.event_url(), Some(&"0".repeat(64)), &json!({"kind": "x"})).await;
    assert_eq!(wrong.status, 401);
    let basic = common::request_with_headers(
        "POST",
        &handle.event_url(),
        &[("Authorization".to_string(), "Basic abc".to_string())],
        b"{}",
    )
    .await;
    assert_eq!(basic.status, 401);
    let petdex_no_auth = common::post_json(&handle.petdex_url(), None, &json!({"state": "idle"})).await;
    assert_eq!(petdex_no_auth.status, 401);

    // A valid v1 event is normalized and broadcast.
    let accepted = common::post_json(
        &handle.event_url(),
        Some(&token),
        &json!({
            "kind": "agent.thinking",
            "source": "claude-code",
            "severity": "warn",
            "payload": {"state": "thinking"}
        }),
    )
    .await;
    assert_eq!(accepted.status, 202);
    let accepted_body = common::json_body(&accepted);
    assert_eq!(accepted_body["accepted"], true);
    assert_eq!(accepted_body["kind"], "agent.thinking");
    assert_eq!(accepted_body["subscribers"], 1);
    let accepted_id = accepted_body["id"].as_str().expect("event id").to_string();
    let event = tokio::time::timeout(Duration::from_secs(1), events.recv())
        .await
        .expect("event timeout")
        .expect("event");
    assert_eq!(event.id, accepted_id);
    assert_eq!(event.kind, "agent.thinking");
    assert_eq!(event.source, "claude-code");
    assert_eq!(event.severity, EventSeverity::Warn);
    assert_eq!(event.payload["state"], "thinking");

    // The Petdex route normalizes state-only payloads.
    let petdex = common::post_json(
        &handle.petdex_url(),
        Some(&token),
        &json!({"state": "waiting_approval", "agent": "nova"}),
    )
    .await;
    assert_eq!(petdex.status, 202);
    assert_eq!(common::json_body(&petdex)["kind"], "petdex.waiting_approval");
    let event = tokio::time::timeout(Duration::from_secs(1), events.recv())
        .await
        .expect("event timeout")
        .expect("event");
    assert_eq!(event.kind, "petdex.waiting_approval");
    assert_eq!(event.source, "petdex");
    assert_eq!(event.severity, EventSeverity::Warn);
    assert_eq!(event.payload["agent"], "nova");

    let petdex_error = common::post_json(
        &handle.petdex_url(),
        Some(&token),
        &json!({"event": "petdex.failed", "state": "error"}),
    )
    .await;
    assert_eq!(petdex_error.status, 202);
    let event = tokio::time::timeout(Duration::from_secs(1), events.recv())
        .await
        .expect("event timeout")
        .expect("event");
    assert_eq!(event.kind, "petdex.failed");
    assert_eq!(event.severity, EventSeverity::Error);

    // Invalid payloads are rejected with 400.
    let bad_json = common::request("POST", &handle.event_url(), Some(&token), b"{not json").await;
    assert_eq!(bad_json.status, 400);
    let missing_kind =
        common::post_json(&handle.event_url(), Some(&token), &json!({"source": "x"})).await;
    assert_eq!(missing_kind.status, 400);
    let bad_severity = common::post_json(
        &handle.event_url(),
        Some(&token),
        &json!({"kind": "x", "severity": "explode"}),
    )
    .await;
    assert_eq!(bad_severity.status, 400);

    // Bodies over 64 KiB are rejected with 413.
    let huge = format!("{{\"kind\":\"x\",\"payload\":\"{}\"}}", "a".repeat(70_000));
    let oversized = common::request_with_headers(
        "POST",
        &handle.event_url(),
        &auth_headers(&token),
        huge.as_bytes(),
    )
    .await;
    assert_eq!(oversized.status, 413);

    // Non-loopback bind addresses are refused.
    let unsafe_config = EventServerConfig {
        bind_addr: "0.0.0.0:17777".parse().expect("addr"),
        token: Some(token.clone()),
        token_path: Some(dir.file("unused")),
        ..EventServerConfig::default()
    };
    assert!(EventServer::new(unsafe_config).is_err());

    handle.shutdown().await;
}

#[test]
fn token_generation_is_256_bit_and_reload_is_stable() {
    let dir = common::TempDir::new("token");
    let path = dir.file("nested/state/token");
    let first = load_or_create_token(&path).expect("create token");
    assert_eq!(first.len(), 64);
    assert!(first.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(load_or_create_token(&path).expect("reload token"), first);
    std::fs::write(&path, "short\n").expect("corrupt token file");
    let regenerated = load_or_create_token(&path).expect("regenerate token");
    assert_eq!(regenerated.len(), 64);
    assert_ne!(regenerated, first);
    assert_eq!(
        std::fs::read_to_string(&path).expect("read token").trim(),
        regenerated
    );

    let weak_config = EventServerConfig {
        bind_addr: "127.0.0.1:0".parse().expect("addr"),
        token: Some("too-short".into()),
        token_path: Some(dir.file("unused")),
        ..EventServerConfig::default()
    };
    assert!(EventServer::new(weak_config).is_err());
}

#[test]
fn osc133_and_spinner_state_machine_emits_signals() {
    let mut sm = TerminalStateMachine::new(100);
    assert_eq!(sm.phase(), TerminalPhase::Idle);
    assert!(!sm.saw_prompt());

    let signals = sm.feed(b"\x1b]133;A\x07", 0);
    assert_eq!(signals, vec![TerminalSignal::PromptReady]);
    assert_eq!(sm.phase(), TerminalPhase::Prompt);
    assert!(sm.saw_prompt());

    // Command text between B and C, with the C marker split across feeds.
    assert!(sm.feed(b"\x1b]133;B\x07cargo test\r", 10).is_empty());
    assert!(sm.feed(b"\x1b]133;", 20).is_empty());
    let signals = sm.feed(b"C\x1b\\", 30);
    assert_eq!(
        signals,
        vec![TerminalSignal::CommandStart {
            command: Some("cargo test".into())
        }]
    );
    assert_eq!(sm.phase(), TerminalPhase::Running);

    // Braille spinner activates once and expires after the idle window.
    let signals = sm.feed("⠋".as_bytes(), 40);
    assert_eq!(
        signals,
        vec![TerminalSignal::SpinnerActive {
            label: Some("working".into())
        }]
    );
    assert!(sm.is_spinning());
    assert!(sm.feed("⠙".as_bytes(), 60).is_empty());
    assert!(sm.tick(100).is_empty());
    assert_eq!(sm.tick(160), vec![TerminalSignal::SpinnerIdle]);
    assert!(!sm.is_spinning());
    assert_eq!(sm.phase(), TerminalPhase::Running);

    // D closes the command with fork exit code and stops an active spinner.
    assert_eq!(sm.feed("⠹".as_bytes(), 200).len(), 1);
    let signals = sm.feed(b"\x1b]133;D;0\x07", 210);
    assert_eq!(
        signals,
        vec![
            TerminalSignal::CommandFinished {
                exit_code: Some(0)
            },
            TerminalSignal::SpinnerIdle
        ]
    );
    assert_eq!(sm.phase(), TerminalPhase::Idle);
    assert!(!sm.is_spinning());

    sm.feed(b"\x1b]133;C\x07", 300);
    let signals = sm.feed(b"\x1b]133;D;101\x07", 310);
    assert_eq!(
        signals,
        vec![TerminalSignal::CommandFinished {
            exit_code: Some(101)
        }]
    );
    sm.feed(b"\x1b]133;C\x07", 320);
    let signals = sm.feed(b"\x1b]133;D\x07", 330);
    assert_eq!(
        signals,
        vec![TerminalSignal::CommandFinished { exit_code: None }]
    );

    let signals = sm.feed(b"\x1b]0;my-title\x07", 340);
    assert_eq!(
        signals,
        vec![TerminalSignal::TitleChanged {
            title: "my-title".into()
        }]
    );

    // ASCII spinners only count rewritten frames (CR/BS), not ordinary output.
    let mut ascii = TerminalStateMachine::new(100);
    assert!(ascii.feed(b"a-b/c-d", 0).is_empty());
    let signals = ascii.feed(b"\r|\r/\r-\r|", 10);
    assert_eq!(
        signals
            .iter()
            .filter(|signal| matches!(signal, TerminalSignal::SpinnerActive { .. }))
            .count(),
        1
    );
    assert_eq!(ascii.tick(200), vec![TerminalSignal::SpinnerIdle]);

    let mut finishing = TerminalStateMachine::new(50);
    finishing.feed(b"\x1b]133;C\x07", 0);
    let signals = finishing.finish(Some(7), 10);
    assert_eq!(
        signals,
        vec![TerminalSignal::CommandFinished {
            exit_code: Some(7)
        }]
    );
    assert_eq!(finishing.phase(), TerminalPhase::Idle);
}

#[tokio::test]
async fn session_tailer_handles_partial_lines_filters_and_maps_events() {
    let dir = common::TempDir::new("tailer");
    let path = dir.file("sessions/sess-1.jsonl");
    let mut tailer = JsonlSessionTailer::new(&path);
    assert!(tailer.poll().expect("poll missing").is_empty());

    let start = SessionRecord {
        session_id: "sess-1".into(),
        timestamp_rfc3339: "2026-12-25T16:00:00Z".into(),
        kind: "session.start".into(),
        payload: json!({"command": "cargo"}),
    };
    append_session_record(&path, &start).expect("append start");
    assert_eq!(tailer.poll().expect("poll start"), vec![start.clone()]);
    assert_eq!(
        tailer.offset(),
        std::fs::metadata(&path).expect("metadata").len()
    );

    let signal = SessionRecord {
        session_id: "sess-1".into(),
        timestamp_rfc3339: "2026-12-25T16:00:01Z".into(),
        kind: "terminal.signal".into(),
        payload: json!({
            "signal": {"signal": "command_finished", "exit_code": 2},
            "event_kind": "terminal.command_finished"
        }),
    };
    let end = SessionRecord {
        session_id: "sess-1".into(),
        timestamp_rfc3339: "2026-12-25T16:00:02Z".into(),
        kind: "session.end".into(),
        payload: json!({"exit_code": 0, "success": true}),
    };
    append_session_record(&path, &signal).expect("append signal");
    append_session_record(&path, &end).expect("append end");
    assert_eq!(tailer.poll().expect("poll appended").len(), 2);
    assert!(tailer.poll().expect("poll idle").is_empty());

    // A split line stays buffered until its newline arrives.
    let other = SessionRecord {
        session_id: "sess-2".into(),
        timestamp_rfc3339: "2026-12-25T16:00:03Z".into(),
        kind: "session.start".into(),
        payload: json!({}),
    };
    let mut file = OpenOptions::new().append(true).open(&path).expect("open append");
    file.write_all(serde_json::to_string(&other).expect("serialize").as_bytes())
        .expect("write partial line");
    file.flush().expect("flush partial");
    assert!(tailer.poll().expect("poll partial").is_empty());
    writeln!(file).expect("write newline");
    file.flush().expect("flush newline");
    let records = tailer.poll().expect("poll complete");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].session_id, "sess-2");

    let mut filtered = JsonlSessionTailer::new(&path).with_session_filter("sess-1");
    assert_eq!(filtered.poll().expect("poll filtered").len(), 3);

    let event = record_to_event(&signal);
    assert_eq!(event.kind, "terminal.command_finished");
    assert_eq!(event.source, "pty:sess-1");
    assert_eq!(event.severity, EventSeverity::Error);
    assert_eq!(event.payload["session_id"], "sess-1");
    let event = record_to_event(&end);
    assert_eq!(event.kind, "session.ended");
    assert_eq!(event.severity, EventSeverity::Info);
    assert_eq!(record_to_event(&start).kind, "session.started");

    // A malformed line is skipped without dropping the valid record after it.
    {
        let mut file = OpenOptions::new()
            .append(true)
            .open(&path)
            .expect("open append malformed");
        file.write_all(b"{not valid json}\n")
            .expect("write malformed line");
        writeln!(file, "{}", serde_json::to_string(&other).expect("serialize"))
            .expect("write valid line after malformed");
        file.flush().expect("flush malformed batch");
    }
    let records = tailer.poll().expect("poll after malformed line");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].session_id, "sess-2");

    // Truncation resets the tailer to the new file contents.
    std::fs::write(
        &path,
        format!("{}\n", serde_json::to_string(&start).expect("serialize")),
    )
    .expect("truncate log");
    let records = tailer.poll().expect("poll after truncate");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].session_id, "sess-1");
}

#[tokio::test]
async fn session_tailer_run_streams_events_until_shutdown() {
    let dir = common::TempDir::new("tailer-run");
    let path = dir.file("sessions/run.jsonl");
    let mut tailer = JsonlSessionTailer::new(&path);
    let (tx, mut rx) = mpsc::channel(16);
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let task = tokio::spawn(async move {
        tailer
            .run(tx, Duration::from_millis(15), shutdown_rx)
            .await
    });
    append_session_record(
        &path,
        &SessionRecord {
            session_id: "run".into(),
            timestamp_rfc3339: "2026-12-25T16:00:00Z".into(),
            kind: "session.start".into(),
            payload: json!({}),
        },
    )
    .expect("append start");
    let event = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .expect("event timeout")
        .expect("event");
    assert_eq!(event.kind, "session.started");
    shutdown_tx.send(true).expect("send shutdown");
    let result = tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .expect("join timeout")
        .expect("join");
    result.expect("tailer run ok");
}

#[test]
fn terminal_signals_map_to_normalized_events() {
    let event = signal_to_event(
        "sess-9",
        &TerminalSignal::CommandFinished {
            exit_code: Some(3),
        },
    );
    assert_eq!(event.kind, "terminal.command_finished");
    assert_eq!(event.source, "pty:sess-9");
    assert_eq!(event.severity, EventSeverity::Error);
    assert_eq!(event.payload["session_id"], "sess-9");
    let event = signal_to_event(
        "sess-9",
        &TerminalSignal::CommandFinished {
            exit_code: Some(0),
        },
    );
    assert_eq!(event.severity, EventSeverity::Info);
    assert_eq!(
        signal_to_event("sess-9", &TerminalSignal::SpinnerActive { label: None }).kind,
        "terminal.spinner_active"
    );
    assert_eq!(
        signal_to_event("s", &TerminalSignal::PromptReady).kind,
        "terminal.prompt_ready"
    );
    assert_eq!(
        signal_to_event("s", &TerminalSignal::SpinnerIdle).kind,
        "terminal.spinner_idle"
    );
    assert_eq!(
        signal_to_event("s", &TerminalSignal::TitleChanged { title: "t".into() }).kind,
        "terminal.title_changed"
    );
}

// Real PTY sessions use portable-pty's ConPTY backend on Windows, which can be
// unavailable in nested/headless agent sandboxes. Unix CI exercises this path.
#[cfg(unix)]
#[tokio::test]
async fn pty_wrap_runs_command_and_writes_session_log() {
    let dir = common::TempDir::new("pty");
    let log = dir.file("sessions/pty.jsonl");
    let (command, args) = if cfg!(windows) {
        ("cmd", vec!["/C".to_string(), "echo hello-pty".to_string()])
    } else {
        ("sh", vec!["-c".to_string(), "echo hello-pty".to_string()])
    };
    let options = WrapOptions::new(command, args)
        .with_session_log(&log)
        .with_session_id("sess-pty-ok")
        .with_echo_stdout(false);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let exit = tokio::time::timeout(Duration::from_secs(20), wrap_with_events(options, tx))
        .await
        .expect("pty timeout")
        .expect("pty run");
    assert_eq!(exit.session_id, "sess-pty-ok");
    assert_eq!(exit.exit_code, 0);
    assert!(exit.success);
    assert_eq!(exit.session_log.as_deref(), Some(log.as_path()));
    let mut streamed = Vec::new();
    while let Ok(event) = rx.try_recv() {
        streamed.push(event);
    }
    assert_eq!(streamed.len(), exit.event_count);

    let records = JsonlSessionTailer::new(&log).poll().expect("tail log");
    assert!(!records.is_empty());
    assert!(records.iter().all(|record| record.session_id == "sess-pty-ok"));
    assert_eq!(records.first().map(|record| record.kind.as_str()), Some("session.start"));
    assert_eq!(records.last().map(|record| record.kind.as_str()), Some("session.end"));
    let end_payload = &records.last().expect("end record").payload;
    assert_eq!(end_payload["exit_code"], 0);
    assert_eq!(end_payload["success"], true);
}

#[cfg(unix)]
#[tokio::test]
async fn pty_wrap_reports_nonzero_exit_code() {
    let dir = common::TempDir::new("pty-exit");
    let log = dir.file("sessions/pty-exit.jsonl");
    let (command, args) = if cfg!(windows) {
        ("cmd", vec!["/C".to_string(), "exit 7".to_string()])
    } else {
        ("sh", vec!["-c".to_string(), "exit 7".to_string()])
    };
    let options = WrapOptions::new(command, args)
        .with_session_log(&log)
        .with_session_id("sess-pty-exit")
        .with_echo_stdout(false);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let exit = tokio::time::timeout(Duration::from_secs(20), wrap_with_events(options, tx))
        .await
        .expect("pty timeout")
        .expect("pty run");
    assert_eq!(exit.exit_code, 7);
    assert!(!exit.success);
    let records = JsonlSessionTailer::new(&log).poll().expect("tail log");
    let end_payload = records
        .iter()
        .find(|record| record.kind == "session.end")
        .expect("end record")
        .payload
        .clone();
    assert_eq!(end_payload["exit_code"], 7);
    assert_eq!(end_payload["success"], false);
}
