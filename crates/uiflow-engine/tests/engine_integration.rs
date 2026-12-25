use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use uiflow_core::testing::{sample_event, sample_workflow};
use uiflow_core::{sha256_hex, CoreError, PolicyEffect};
use uiflow_engine::patcher::{JournalEntry, JournalRecord};
use uiflow_engine::{
    load_workflow, unified_diff, validate_workflow, ActionDisposition, ConfigPatcher,
    FileOperation, HeaderStyle, JsoncPatcher, ManagedFile, ManagedWriteOutcome, MarkerBlock,
    MarkerStyle, RollbackOutcome, SkillCompiler, TargetAgent, TomlPatcher, TrustStatus, TrustStore,
    TxStatus, WorkflowRunner,
};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "uiflow-engine-it-{label}-{}-{nanos}-{seq}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn join(&self, rel: &str) -> PathBuf {
        self.path.join(rel)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn write(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("mkdir");
    }
    fs::write(path, bytes).expect("write");
}

fn temp_files_in(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.contains(".uiflow-") && name.ends_with(".tmp") {
                out.push(name);
            }
            if entry.path().is_dir() {
                out.extend(temp_files_in(&entry.path()));
            }
        }
    }
    out
}

#[test]
fn wal_transaction_backs_up_and_rolls_back_byte_identically() {
    let tmp = TempDir::new("wal");
    let root = tmp.join("uiflow-home");
    let work = tmp.join("work");
    let patcher = ConfigPatcher::new(&root).with_retry_policy(2, Duration::from_millis(1));

    let existing = work.join("config.toml");
    let new_file = work.join("nested/new.jsonc");
    let deleted = work.join("obsolete.conf");
    let twins_a = work.join("a.txt");
    let twins_b = work.join("b.txt");

    let original_existing = b"# theme\r\nfont = \"Mono\"\n// caf\xc3\xa9 \xe2\x9c\x93".to_vec();
    let original_deleted = b"delete me exactly\n\x00\x01\x02".to_vec();
    let original_twin = b"same original payload".to_vec();
    write(&existing, &original_existing);
    write(&deleted, &original_deleted);
    write(&twins_a, &original_twin);
    write(&twins_b, &original_twin);

    assert_eq!(patcher.journal_path(), root.join("state/journal.jsonl"));
    assert_eq!(patcher.backups_dir(), root.join("backups"));
    assert!(patcher.journal_records().expect("empty journal").is_empty());

    let new_existing = b"# theme\nfont = \"JetBrains Mono\"\n".to_vec();
    let new_file_content = b"{\n  \"editor.fontSize\": 13\n}\n".to_vec();
    let ops = vec![
        FileOperation::write(&existing, new_existing.clone()),
        FileOperation::write(&new_file, new_file_content.clone()),
        FileOperation::delete(&deleted),
        FileOperation::write(&twins_a, b"changed a".to_vec()),
        FileOperation::write(&twins_b, b"changed b".to_vec()),
    ];
    let receipt = patcher.apply_transaction(&ops).expect("apply transaction");
    assert!(receipt.tx_id.starts_with("tx-"));
    assert_eq!(
        receipt.backup_dir,
        root.join("backups").join(&receipt.tx_id)
    );
    assert_eq!(receipt.files.len(), 5);
    assert!(receipt.committed_at_rfc3339.ends_with('Z'));

    assert_eq!(fs::read(&existing).expect("read"), new_existing);
    assert_eq!(fs::read(&new_file).expect("read"), new_file_content);
    assert!(!deleted.exists());
    assert_eq!(fs::read(&twins_a).expect("read"), b"changed a");
    assert_eq!(fs::read(&twins_b).expect("read"), b"changed b");

    // Content-addressed backups: names are SHA-256 digests and identical originals share a blob.
    let mut backups: Vec<String> = fs::read_dir(&receipt.backup_dir)
        .expect("backup dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .to_string()
        })
        .collect();
    backups.sort();
    assert_eq!(
        backups.len(),
        3,
        "existing, deleted, and one shared twin blob"
    );
    for name in &backups {
        assert!(name.ends_with(".bak"));
        assert_eq!(name.len(), 64 + 4);
        assert!(name[..64].bytes().all(|b| b.is_ascii_hexdigit()));
    }
    let twin_sha = sha256_hex(&original_twin);
    assert!(backups.contains(&format!("{twin_sha}.bak")));
    let deleted_sha = sha256_hex(&original_deleted);
    assert_eq!(
        fs::read(receipt.backup_dir.join(format!("{deleted_sha}.bak"))).expect("backup"),
        original_deleted
    );

    // Journal contains exactly one begin record followed by one commit record.
    let records = patcher.journal_records().expect("journal");
    assert_eq!(records.len(), 2);
    match &records[0] {
        JournalRecord::Begin { tx_id, entries, .. } => {
            assert_eq!(tx_id, &receipt.tx_id);
            assert_eq!(entries.len(), 5);
            let delete_entry = entries
                .iter()
                .find(|entry| entry.target_path == deleted)
                .expect("delete entry");
            assert!(delete_entry.existed_before);
            assert!(delete_entry.new_sha256.is_none());
            assert!(delete_entry.staged_path.is_none());
            let new_entry = entries
                .iter()
                .find(|entry| entry.target_path == new_file)
                .expect("new entry");
            assert!(!new_entry.existed_before);
            assert_eq!(
                new_entry.new_sha256.as_deref(),
                Some(sha256_hex(&new_file_content).as_str())
            );
        }
        other => panic!("expected begin record, got {other:?}"),
    }
    assert!(matches!(&records[1], JournalRecord::Commit { tx_id, .. } if tx_id == &receipt.tx_id));

    let transactions = patcher.list_transactions().expect("list");
    assert_eq!(transactions.len(), 1);
    assert_eq!(transactions[0].status, TxStatus::Committed);
    assert_eq!(transactions[0].target_count, 5);

    // Rollback restores every byte and removes files that did not exist before.
    let outcome: RollbackOutcome = patcher.rollback(&receipt.tx_id).expect("rollback");
    assert!(!outcome.already_rolled_back);
    assert_eq!(outcome.restored.len(), 4);
    assert_eq!(outcome.removed, vec![new_file.clone()]);
    assert_eq!(fs::read(&existing).expect("read"), original_existing);
    assert_eq!(fs::read(&deleted).expect("read"), original_deleted);
    assert_eq!(fs::read(&twins_a).expect("read"), original_twin);
    assert_eq!(fs::read(&twins_b).expect("read"), original_twin);
    assert!(!new_file.exists());

    let records = patcher.journal_records().expect("journal");
    assert_eq!(records.len(), 3);
    assert!(
        matches!(&records[2], JournalRecord::Rollback { tx_id, .. } if tx_id == &receipt.tx_id)
    );

    // Rollback is idempotent.
    let again = patcher.undo(&receipt.tx_id).expect("rollback again");
    assert!(again.already_rolled_back);
    assert!(again.restored.is_empty() && again.removed.is_empty());
    assert_eq!(
        patcher.list_transactions().expect("list")[0].status,
        TxStatus::RolledBack
    );

    // No staged temp files remain anywhere in the working tree.
    assert!(
        temp_files_in(&work).is_empty(),
        "staged temp files must be cleaned up"
    );
}

#[test]
fn undo_last_walks_back_committed_transactions_and_rejects_bad_ops() {
    let tmp = TempDir::new("undo");
    let patcher =
        ConfigPatcher::new(tmp.join("uiflow-home")).with_retry_policy(1, Duration::from_millis(1));
    let file = tmp.join("work/app.conf");
    write(&file, b"v0");

    assert!(patcher.apply_transaction(&[]).is_err());
    assert!(patcher
        .apply_transaction(&[
            FileOperation::write(&file, b"a".to_vec()),
            FileOperation::write(&file, b"b".to_vec()),
        ])
        .is_err());
    assert!(matches!(patcher.undo_last(), Err(CoreError::NotFound(_))));
    assert!(matches!(
        patcher.rollback("tx-missing"),
        Err(CoreError::NotFound(_))
    ));

    let tx1 = patcher
        .apply_transaction(&[FileOperation::write(&file, b"v1".to_vec())])
        .expect("tx1");
    let created = tmp.join("work/extra.conf");
    let tx2 = patcher
        .apply_transaction(&[
            FileOperation::write(&file, b"v2".to_vec()),
            FileOperation::write(&created, b"extra".to_vec()),
        ])
        .expect("tx2");
    let tx3 = patcher
        .apply_transaction(&[FileOperation::write_text(&file, "v3")])
        .expect("tx3");
    assert_eq!(fs::read(&file).expect("read"), b"v3");
    assert!(created.exists());

    let undo3 = patcher.undo_last().expect("undo tx3");
    assert_eq!(undo3.tx_id, tx3.tx_id);
    assert_eq!(fs::read(&file).expect("read"), b"v2");

    let undo2 = patcher.undo(&tx2.tx_id).expect("undo tx2");
    assert_eq!(undo2.tx_id, tx2.tx_id);
    assert_eq!(undo2.removed, vec![created.clone()]);
    assert!(!created.exists());
    assert_eq!(fs::read(&file).expect("read"), b"v1");

    let undo1 = patcher.undo_last().expect("undo tx1");
    assert_eq!(undo1.tx_id, tx1.tx_id);
    assert_eq!(fs::read(&file).expect("read"), b"v0");
    assert!(matches!(patcher.undo_last(), Err(CoreError::NotFound(_))));

    // Deleting a missing file is a recorded no-op and rollback is harmless.
    let missing = tmp.join("work/never-existed.conf");
    let tx4 = patcher
        .apply_transaction(&[FileOperation::delete(&missing)])
        .expect("delete missing");
    let outcome = patcher.rollback(&tx4.tx_id).expect("rollback noop delete");
    assert!(outcome.restored.is_empty() && outcome.removed.is_empty());
    assert!(!missing.exists());

    // Deleting an existing file restores it byte-identically on rollback.
    let doomed = tmp.join("work/doomed.bin");
    let doomed_bytes = b"\x00\xffbinary\r\npayload".to_vec();
    write(&doomed, &doomed_bytes);
    let tx5 = patcher
        .apply_transaction(&[FileOperation::delete(&doomed)])
        .expect("delete existing");
    assert!(!doomed.exists());
    patcher.rollback(&tx5.tx_id).expect("restore deleted");
    assert_eq!(fs::read(&doomed).expect("read"), doomed_bytes);
}

#[test]
fn interrupted_transaction_is_recovered_and_torn_journal_tail_repaired() {
    let tmp = TempDir::new("recover");
    let root = tmp.join("uiflow-home");
    let patcher = ConfigPatcher::new(&root).with_retry_policy(1, Duration::from_millis(1));
    let target_renamed = tmp.join("work/renamed.conf");
    let target_pending = tmp.join("work/pending.conf");
    let before_a = b"before A".to_vec();
    let before_b = b"before B".to_vec();
    let after_a = b"after A".to_vec();
    let after_b = b"after B".to_vec();
    write(&target_renamed, &before_a);
    write(&target_pending, &before_b);

    let tx_id = "tx-crash-1";
    let backup_dir = patcher.backup_dir(tx_id);
    fs::create_dir_all(&backup_dir).expect("backup dir");
    let backup_a = backup_dir.join(format!("{}.bak", sha256_hex(&before_a)));
    let backup_b = backup_dir.join(format!("{}.bak", sha256_hex(&before_b)));
    write(&backup_a, &before_a);
    write(&backup_b, &before_b);

    // Entry A was renamed before the crash; entry B is still staged.
    write(&target_renamed, &after_a);
    let staged_b = tmp.join("work/.pending.conf.uiflow-crash.tmp");
    write(&staged_b, &after_b);

    let begin = JournalRecord::Begin {
        tx_id: tx_id.to_string(),
        timestamp_rfc3339: "2026-12-25T16:00:00Z".to_string(),
        entries: vec![
            JournalEntry {
                target_path: target_renamed.clone(),
                existed_before: true,
                original_sha256: Some(sha256_hex(&before_a)),
                backup_path: Some(backup_a),
                new_sha256: Some(sha256_hex(&after_a)),
                staged_path: Some(tmp.join("work/.renamed.gone.tmp")),
            },
            JournalEntry {
                target_path: target_pending.clone(),
                existed_before: true,
                original_sha256: Some(sha256_hex(&before_b)),
                backup_path: Some(backup_b),
                new_sha256: Some(sha256_hex(&after_b)),
                staged_path: Some(staged_b.clone()),
            },
        ],
    };
    fs::create_dir_all(patcher.state_dir()).expect("state dir");
    let mut journal = serde_json::to_string(&begin).expect("serialize begin");
    journal.push('\n');
    journal.push_str("{\"phase\":\"commit\",\"tx_id\":\"tx-cras"); // torn tail
    fs::write(patcher.journal_path(), journal).expect("write journal");

    // Torn tail is ignored when reading records.
    assert_eq!(patcher.journal_records().expect("journal").len(), 1);

    let recovered = patcher.recover_incomplete().expect("recover");
    assert_eq!(recovered, vec![tx_id.to_string()]);
    assert_eq!(fs::read(&target_renamed).expect("read"), before_a);
    assert_eq!(fs::read(&target_pending).expect("read"), before_b);
    assert!(!staged_b.exists());
    assert!(patcher
        .recover_incomplete()
        .expect("second recover")
        .is_empty());

    let records = patcher.journal_records().expect("repaired journal");
    assert_eq!(records.len(), 2);
    assert!(matches!(
        &records[1],
        JournalRecord::Abort { tx_id: id, reason, .. } if id == tx_id && reason.contains("recovered")
    ));
    assert_eq!(
        patcher.list_transactions().expect("list")[0].status,
        TxStatus::Aborted
    );
}

#[test]
fn managed_file_writer_refuses_user_files_and_updates_transactionally() {
    let tmp = TempDir::new("managed");
    let patcher =
        ConfigPatcher::new(tmp.join("uiflow-home")).with_retry_policy(1, Duration::from_millis(1));
    let managed_path = tmp.join("notes/rules.md");

    let first = patcher
        .write_managed_file(&managed_path, "hello managed\n", false)
        .expect("create managed");
    let tx_id = match first {
        ManagedWriteOutcome::Written {
            tx_id,
            previous_sha256,
            ..
        } => {
            assert!(previous_sha256.is_none());
            tx_id
        }
        other => panic!("expected write, got {other:?}"),
    };
    let rendered = fs::read_to_string(&managed_path).expect("read managed");
    assert!(rendered.starts_with("<!-- uiflow:managed sha256="));
    let inspection = ManagedFile::inspect(&rendered);
    assert!(inspection.managed && inspection.intact);
    assert_eq!(inspection.payload, "hello managed\n");

    let journal_len = patcher.journal_records().expect("journal").len();
    let second = patcher
        .write_managed_file(&managed_path, "hello managed\n", false)
        .expect("unchanged");
    assert!(matches!(second, ManagedWriteOutcome::Unchanged { .. }));
    assert_eq!(
        patcher.journal_records().expect("journal").len(),
        journal_len
    );

    let updated = patcher
        .write_managed_file(&managed_path, "updated managed\n", false)
        .expect("update managed");
    let update_tx = match updated {
        ManagedWriteOutcome::Written {
            tx_id,
            previous_sha256,
            ..
        } => {
            assert_eq!(
                previous_sha256.as_deref(),
                Some(sha256_hex(b"hello managed\n").as_str())
            );
            tx_id
        }
        other => panic!("expected update, got {other:?}"),
    };
    assert_eq!(
        ManagedFile::inspect(&fs::read_to_string(&managed_path).expect("read")).payload,
        "updated managed\n"
    );
    patcher.rollback(&update_tx).expect("rollback update");
    assert_eq!(fs::read_to_string(&managed_path).expect("read"), rendered);

    // User-owned files without the managed header are never overwritten.
    let user_file = tmp.join("notes/user.md");
    write(&user_file, b"# my file\n");
    let refusal = patcher.write_managed_file(&user_file, "generated\n", false);
    assert!(matches!(refusal, Err(CoreError::PolicyDenied(_))));
    assert_eq!(fs::read_to_string(&user_file).expect("read"), "# my file\n");

    // Locally edited managed files are protected unless explicitly forced.
    let tampered = fs::read_to_string(&managed_path)
        .expect("read")
        .replace("hello managed", "edited by hand");
    write(&managed_path, tampered.as_bytes());
    assert!(matches!(
        patcher.write_managed_file(&managed_path, "regenerated\n", false),
        Err(CoreError::PolicyDenied(_))
    ));
    assert_eq!(fs::read_to_string(&managed_path).expect("read"), tampered);
    assert!(matches!(
        patcher
            .write_managed_file(&managed_path, "regenerated\n", true)
            .expect("forced write"),
        ManagedWriteOutcome::Written { .. }
    ));

    // .mdc files place the header after frontmatter; TOML gets a hash comment header.
    let mdc_path = tmp.join("rules/demo.mdc");
    let mdc_payload = "---\ndescription: demo\n---\nBody\n";
    patcher
        .write_managed_file(&mdc_path, mdc_payload, false)
        .expect("write mdc");
    let mdc = fs::read_to_string(&mdc_path).expect("read mdc");
    assert!(mdc.starts_with("---\ndescription: demo\n---\n<!-- uiflow:managed sha256="));
    assert_eq!(ManagedFile::inspect(&mdc).payload, mdc_payload);

    let toml_path = tmp.join("rules/command.toml");
    patcher
        .write_managed_file(&toml_path, "prompt = \"hi\"\n", false)
        .expect("write toml");
    let toml_text = fs::read_to_string(&toml_path).expect("read toml");
    assert!(toml_text.starts_with("# uiflow:managed sha256="));
    assert!(ManagedFile::inspect(&toml_text).managed);
    assert_eq!(
        HeaderStyle::parse_header_line(toml_text.lines().next().unwrap_or("")),
        ManagedFile::inspect(&toml_text).sha256
    );
    let _ = tx_id;
}

#[tokio::test]
async fn end_to_end_workflow_skills_and_trust_flow() {
    let home = TempDir::new("e2e");
    let home_path = home.path();

    // Canonical skill, command, and workflow sources under ~/.uiflow.
    write(
        &home_path.join(".uiflow/skills/focus-build/SKILL.md"),
        b"---\nname: focus-build\ndescription: Enter deep work on build events\n---\nSwitch to deep work when a build fails.\n",
    );
    write(
        &home_path.join(".uiflow/commands/check-status.md"),
        b"Report the workspace status as a short bullet list.\n",
    );
    let workflow = sample_workflow();
    let workflow_path = home_path.join(".uiflow/workflows/focus/workflow.v1.json");
    write(
        &workflow_path,
        serde_json::to_string_pretty(&workflow)
            .expect("serialize workflow")
            .as_bytes(),
    );

    // 1. Workflow loads from disk and passes strict validation.
    let loaded = load_workflow(workflow_path.parent().expect("dir")).expect("load workflow");
    assert_eq!(loaded, workflow);
    validate_workflow(&loaded).expect("validate");

    // 2. Skills project to all default agents with managed headers, idempotently.
    let compiler = SkillCompiler::new(home_path);
    let reports = compiler
        .project_default_targets(&Default::default())
        .expect("project default targets");
    assert_eq!(reports.len(), TargetAgent::DEFAULT_TARGETS.len());
    assert!(reports.iter().all(|report| report.skipped.is_empty()));
    assert_eq!(
        reports
            .iter()
            .map(|r| r.written.len() + r.unchanged.len())
            .sum::<usize>(),
        10
    );
    // Codex and Freebuff share `.agents/skills`; the second projection of that file is unchanged.
    assert_eq!(reports.iter().map(|r| r.written.len()).sum::<usize>(), 9);
    assert_eq!(reports.iter().map(|r| r.unchanged.len()).sum::<usize>(), 1);
    let claude = reports
        .iter()
        .find(|report| report.target == TargetAgent::ClaudeCode)
        .expect("claude report");
    let claude_tx = claude.tx_id.clone().expect("claude tx");
    assert!(home_path
        .join(".claude/skills/focus-build/SKILL.md")
        .is_file());
    assert!(home_path.join(".claude/commands/check-status.md").is_file());
    for skill_path in [
        ".claude/skills/focus-build/SKILL.md",
        ".config/opencode/skills/focus-build/SKILL.md",
        ".agents/skills/focus-build/SKILL.md",
    ] {
        let text = fs::read_to_string(home_path.join(skill_path)).expect("skill text");
        assert!(
            text.starts_with("---\n"),
            "{skill_path} must start with frontmatter"
        );
        assert!(text.contains("\n---\n<!-- uiflow:managed sha256="));
        assert!(ManagedFile::inspect(&text).intact);
    }
    assert!(home_path
        .join(".config/opencode/skills/focus-build/SKILL.md")
        .is_file());
    assert!(home_path
        .join(".agents/skills/focus-build/SKILL.md")
        .is_file());
    assert!(home_path.join(".codex/prompts/check-status.md").is_file());
    assert!(home_path
        .join(".gemini/skills/focus-build/SKILL.md")
        .is_file());
    let gemini_toml = fs::read_to_string(home_path.join(".gemini/commands/check-status.toml"))
        .expect("gemini command");
    assert!(gemini_toml.starts_with("# uiflow:managed sha256="));
    assert!(ManagedFile::inspect(&gemini_toml).intact);
    assert!(home_path
        .join(".freebuff/commands/check-status.md")
        .is_file());
    assert!(!home_path.join(".cursor/rules/focus-build.mdc").exists());

    let second = compiler
        .project_default_targets(&Default::default())
        .expect("project again");
    assert!(second.iter().all(|report| !report.has_changes()));
    assert_eq!(second.iter().map(|r| r.unchanged.len()).sum::<usize>(), 10);

    // Undo the Claude Code projection transaction; other targets stay projected.
    let patcher = ConfigPatcher::new(home_path.join(".uiflow"));
    let undo = patcher.undo(&claude_tx).expect("undo claude projection");
    assert_eq!(undo.removed.len(), 2);
    assert!(!home_path
        .join(".claude/skills/focus-build/SKILL.md")
        .exists());
    assert!(home_path
        .join(".config/opencode/skills/focus-build/SKILL.md")
        .is_file());

    // Optional Cursor projection uses .mdc rules with frontmatter first.
    let cursor = compiler
        .project(TargetAgent::Cursor)
        .expect("project cursor");
    assert_eq!(cursor.written.len(), 2);
    let mdc = fs::read_to_string(home_path.join(".cursor/rules/focus-build.mdc")).expect("mdc");
    assert!(mdc.starts_with("---\n"));
    assert!(ManagedFile::inspect(&mdc).intact);

    // 3. L3 trust store persisted at ~/.uiflow/trust.json gates shim execution.
    let mut l3 = workflow.clone();
    assert_eq!(l3.capability_tier, uiflow_core::CapabilityTier::L3Shim);
    l3.rules[0].requires_tier = uiflow_core::CapabilityTier::L3Shim;
    l3.rules[0]
        .actions
        .push(uiflow_core::WorkflowAction::RunShim {
            shim_id: "run-tests".into(),
        });
    let trust_path = home_path.join(".uiflow/trust.json");
    let trust = TrustStore::open(&trust_path).expect("open trust");
    assert!(!trust_path.exists());
    let blocked_runner = WorkflowRunner::new().with_trust_store(trust.clone());
    let event = sample_event();
    let blocked = blocked_runner
        .dispatch_at(&l3, &event, 1)
        .await
        .expect("dispatch blocked");
    assert_eq!(blocked.blocked_l3, 1);
    assert!(blocked.approved_shims.is_empty());
    assert_eq!(blocked.actions_executed(), 2, "L2 actions still auto-apply");
    assert!(blocked
        .outcomes
        .iter()
        .any(|o| matches!(o.disposition, ActionDisposition::Blocked { .. })));

    trust
        .approve_at(&l3.shims[0], "2026-12-25T16:00:00Z")
        .expect("approve shim");
    assert!(trust_path.is_file());
    let persisted = TrustStore::open(&trust_path).expect("reopen trust");
    blocked_runner.rule_engine().reset_cooldowns();
    let approved_runner = WorkflowRunner::new().with_trust_store(persisted.clone());
    let approved = approved_runner
        .dispatch_at(&l3, &event, 10)
        .await
        .expect("dispatch approved");
    assert_eq!(approved.blocked_l3, 0);
    assert_eq!(approved.approved_shims.len(), 1);
    assert_eq!(approved.approved_shims[0].shim_id, "run-tests");

    // 4. With the OSS default policy, the trusted L3 shim escalates for HOOTL.
    let policy_runner = WorkflowRunner::new()
        .with_trust_store(persisted.clone())
        .with_policy(Arc::new(uiflow_core::OssDefaultPolicyEvaluator));
    policy_runner.rule_engine().reset_cooldowns();
    let escalated = policy_runner
        .dispatch_at(&l3, &event, 20)
        .await
        .expect("dispatch policy");
    assert_eq!(escalated.approved_shims.len(), 0);
    assert_eq!(escalated.escalations.len(), 1);
    assert_eq!(escalated.escalations[0].action, "shim.run:run-tests");
    assert_eq!(
        escalated.escalations[0].capability_tier,
        uiflow_core::CapabilityTier::L3Shim
    );

    // 5. Changing the command auto-revokes the persisted approval.
    let mut changed = l3.clone();
    changed.shims[0].args.push("--all-features".into());
    policy_runner.rule_engine().reset_cooldowns();
    let revoked = policy_runner
        .dispatch_at(&changed, &event, 30)
        .await
        .expect("dispatch changed");
    assert_eq!(revoked.blocked_l3, 1);
    assert!(revoked.escalations.is_empty());
    let check = persisted.check(&changed.shims[0]).expect("check changed");
    assert!(!check.approved);
    assert!(!matches!(check.status, TrustStatus::Approved));
    let raw_trust: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&trust_path).expect("trust file")).expect("json");
    assert_eq!(
        raw_trust["approved"]["run-tests"]["revoked"],
        serde_json::Value::Bool(true)
    );
}

#[test]
fn rollback_refuses_superseded_modified_and_aborted_transactions() {
    let tmp = TempDir::new("rollback-conflicts");
    let patcher =
        ConfigPatcher::new(tmp.join("uiflow-home")).with_retry_policy(1, Duration::from_millis(1));
    let file = tmp.join("work/app.conf");
    write(&file, b"v0");

    let tx1 = patcher
        .apply_transaction(&[FileOperation::write_text(&file, "v1")])
        .expect("tx1");
    let tx2 = patcher
        .apply_transaction(&[FileOperation::write_text(&file, "v2")])
        .expect("tx2");

    // tx1 is superseded by tx2 on the same target and must not clobber tx2.
    let err = patcher
        .undo(&tx1.tx_id)
        .expect_err("superseded undo must fail");
    assert!(
        err.to_string().contains("newer committed transaction"),
        "unexpected error: {err}"
    );
    assert_eq!(fs::read_to_string(&file).expect("read"), "v2");

    // Manual edits after the latest transaction block rollback until reverted.
    write(&file, b"v2-manual");
    let err = patcher.undo_last().expect_err("modified target must fail");
    assert!(
        err.to_string().contains("modified after the transaction"),
        "unexpected error: {err}"
    );
    write(&file, b"v2");
    let outcome = patcher.undo_last().expect("undo tx2");
    assert_eq!(outcome.tx_id, tx2.tx_id);
    assert_eq!(fs::read_to_string(&file).expect("read"), "v1");
    let outcome = patcher.undo(&tx1.tx_id).expect("undo tx1");
    assert_eq!(outcome.tx_id, tx1.tx_id);
    assert_eq!(fs::read_to_string(&file).expect("read"), "v0");

    // An aborted transaction was already compensated and cannot be rolled back.
    let target = tmp.join("work/aborted.conf");
    write(&target, b"before");
    let backup_dir = patcher.backup_dir("tx-aborted");
    fs::create_dir_all(&backup_dir).expect("backup dir");
    let backup = backup_dir.join(format!("{}.bak", sha256_hex(b"before")));
    write(&backup, b"before");
    let begin = JournalRecord::Begin {
        tx_id: "tx-aborted".to_string(),
        timestamp_rfc3339: "2026-12-25T16:00:00Z".to_string(),
        entries: vec![JournalEntry {
            target_path: target.clone(),
            existed_before: true,
            original_sha256: Some(sha256_hex(b"before")),
            backup_path: Some(backup),
            new_sha256: Some(sha256_hex(b"after")),
            staged_path: None,
        }],
    };
    let abort = JournalRecord::Abort {
        tx_id: "tx-aborted".to_string(),
        timestamp_rfc3339: "2026-12-25T16:00:01Z".to_string(),
        reason: "simulated failure".to_string(),
    };
    fs::create_dir_all(patcher.state_dir()).expect("state dir");
    let mut journal = fs::read_to_string(patcher.journal_path()).unwrap_or_default();
    journal.push_str(&serde_json::to_string(&begin).expect("begin"));
    journal.push('\n');
    journal.push_str(&serde_json::to_string(&abort).expect("abort"));
    journal.push('\n');
    fs::write(patcher.journal_path(), journal).expect("write journal");
    let err = patcher
        .undo("tx-aborted")
        .expect_err("aborted rollback must fail");
    assert!(
        err.to_string().contains("aborted"),
        "unexpected error: {err}"
    );
    assert_eq!(fs::read_to_string(&target).expect("read"), "before");
    assert!(patcher.recover_incomplete().expect("recover").is_empty());
}

#[test]
fn format_engines_marker_blocks_and_diff_preview_work_with_transactions() {
    let jsonc = r#"{
  // keep this comment
  "editor.tabSize": 2,
  "theme": "old"
}
"#;
    let jsonc_after = JsoncPatcher
        .set_key(jsonc, "editor.fontSize", &json!(13))
        .expect("jsonc set");
    assert!(jsonc_after.contains("// keep this comment"));
    let diff = JsoncPatcher
        .preview_diff(
            "settings.json",
            jsonc,
            &[uiflow_core::PatchOp::SetKey {
                path: "editor.fontSize".into(),
                value: json!(13),
            }],
        )
        .expect("jsonc preview");
    assert_eq!(diff, unified_diff("settings.json", jsonc, &jsonc_after));
    assert!(diff.contains("@@"));
    assert!(diff.contains("\"fontSize\":13"));

    let toml = "# keep\n[editor]\ntabSize = 2 # comment\n";
    let toml_after = TomlPatcher
        .set_key(toml, "editor.fontFamily", &json!("JetBrains Mono"))
        .expect("toml set");
    assert!(toml_after.contains("# keep"));
    assert!(toml_after.contains("tabSize = 2 # comment"));
    let toml_parsed: toml_edit::DocumentMut = toml_after.parse().expect("valid toml");
    assert_eq!(
        toml_parsed["editor"]["fontFamily"].as_str(),
        Some("JetBrains Mono")
    );

    let block = MarkerBlock::new(MarkerStyle::Hash)
        .with(uiflow_engine::KvEntry::new("UI_THEME", "obsidian-slate"));
    let shell = "export PATH=\"$HOME/bin:$PATH\"\n";
    let shell_after = block.inject(shell).expect("inject");
    assert!(MarkerBlock::has_block(&shell_after, MarkerStyle::Hash));
    assert_eq!(shell_after, block.inject(&shell_after).expect("idempotent"));
    let lua_block = MarkerBlock::lua().with(uiflow_engine::KvEntry::integer("tab_width", 2));
    assert!(lua_block
        .inject("return {}\n")
        .expect("lua")
        .contains("-- >>> uiflow >>>"));

    // Apply the generated JSONC and TOML through a WAL transaction and roll it back.
    let tmp = TempDir::new("formats");
    let patcher = ConfigPatcher::new(tmp.join("uiflow-home"));
    let jsonc_path = tmp.join("work/settings.json");
    let toml_path = tmp.join("work/config.toml");
    write(&jsonc_path, jsonc.as_bytes());
    write(&toml_path, toml.as_bytes());
    let receipt = patcher
        .apply_transaction(&[
            FileOperation::write_text(&jsonc_path, &jsonc_after),
            FileOperation::write_text(&toml_path, &toml_after),
        ])
        .expect("apply");
    assert_eq!(fs::read_to_string(&jsonc_path).expect("read"), jsonc_after);
    assert_eq!(fs::read_to_string(&toml_path).expect("read"), toml_after);
    patcher.rollback(&receipt.tx_id).expect("rollback");
    assert_eq!(fs::read_to_string(&jsonc_path).expect("read"), jsonc);
    assert_eq!(fs::read_to_string(&toml_path).expect("read"), toml);
}

#[test]
fn policy_escalation_outcome_is_reported() {
    // A minimal in-test evaluator to check that policy-level Escalate yields a HOOTL request.
    struct EscalateAll;
    impl uiflow_core::PolicyEvaluator for EscalateAll {
        fn evaluate(
            &self,
            action: &str,
            target: &str,
            tier: uiflow_core::CapabilityTier,
        ) -> uiflow_core::BoxFuture<'_, uiflow_core::CoreResult<uiflow_core::PolicyDecision>>
        {
            let action = action.to_string();
            let target = target.to_string();
            Box::pin(async move {
                Ok(uiflow_core::PolicyDecision {
                    effect: PolicyEffect::Escalate,
                    policy_id: Some("org-policy".into()),
                    rule_id: Some("rule-1".into()),
                    reason: format!("{action} on {target} needs approval"),
                    capability_tier: tier,
                })
            })
        }
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let runner = WorkflowRunner::new().with_policy(Arc::new(EscalateAll));
        let report = runner
            .dispatch_at(&sample_workflow(), &sample_event(), 1)
            .await
            .expect("dispatch");
        assert_eq!(report.actions_executed(), 0);
        assert_eq!(report.escalations.len(), 2);
        assert!(report
            .escalations
            .iter()
            .all(|request| request.metadata.get("policy_id") == Some(&json!("org-policy"))));
        assert!(report.outcomes.iter().all(|outcome| matches!(
            outcome.disposition,
            ActionDisposition::EscalationRequested(_)
        )));
    });
}
