// SPDX-License-Identifier: MPL-2.0
//! A stop request can address only a run registered by the local CLI bridge.
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri_plugin_notification::NotificationExt;

#[derive(Default, Clone)]
pub struct Registry(Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>);

pub struct Lease {
    owner: Registry,
    id: String,
    cancelled: Arc<AtomicBool>,
}
impl Registry {
    pub fn begin(&self, id: String) -> Result<Lease, String> {
        let mut runs = self.0.lock().map_err(|_| "Supervisor unavailable")?;
        if id.is_empty() || runs.contains_key(&id) {
            return Err("Conversation already running".into());
        }
        if runs.len() >= 8 {
            return Err("Eight agents already running".into());
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        runs.insert(id.clone(), cancelled.clone());
        Ok(Lease {
            owner: self.clone(),
            id,
            cancelled,
        })
    }
    fn cancel(&self, id: Option<&str>) -> Result<usize, String> {
        let runs = self.0.lock().map_err(|_| "Supervisor unavailable")?;
        let mut count = 0;
        for (key, flag) in runs.iter() {
            if id.is_none() || id == Some(key.as_str()) {
                flag.store(true, Ordering::Release);
                count += 1;
            }
        }
        Ok(count)
    }
}
impl Lease {
    pub fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if let Ok(mut runs) = self.owner.0.lock() {
            runs.remove(&self.id);
        }
    }
}

#[tauri::command]
pub fn active_runs(state: tauri::State<'_, Registry>) -> Result<Vec<String>, String> {
    let runs = state.0.lock().map_err(|_| "Supervisor unavailable")?;
    Ok(runs.keys().cloned().collect())
}

#[tauri::command]
pub fn stop_managed(
    state: tauri::State<'_, Registry>,
    id: Option<String>,
) -> Result<usize, String> {
    state.cancel(id.as_deref())
}
#[tauri::command]
pub fn notify_inbox(app: tauri::AppHandle, kind: String) -> Result<(), String> {
    let body = match kind.as_str() {
        "approval" => "An agent needs your decision. Open Inbox to review.",
        "question" => "An agent asked a question. Reply in Inbox.",
        "failure" => "A managed task failed. Check the activity log.",
        "handoff" => "A follow-up task is ready for review in Inbox.",
        "complete" => "A managed task finished. Open Activity for details.",
        _ => return Err("Unknown notification".into()),
    };
    app.notification()
        .builder()
        .title("FormaDeck")
        .body(body)
        .show()
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(windows)]
    fn stops_a_real_group_without_affecting_another() {
        use command_group::CommandGroup;
        use std::process::{Command, Stdio};
        let spawn = || Command::new("ping.exe")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .group().kill_on_drop(true).creation_flags(0x08000000).spawn().unwrap();
        let mut first = spawn();
        let mut second = spawn();
        first.kill().unwrap();
        assert!(!first.wait().unwrap().success());
        assert!(second.try_wait().unwrap().is_none());
        second.kill().unwrap();
        second.wait().unwrap();
    }

    #[test]
    fn stops_only_registered_runs() {
        let r = Registry::default();
        let a = r.begin("a".into()).unwrap();
        let b = r.begin("b".into()).unwrap();
        assert!(r.begin("a".into()).is_err());
        assert_eq!(r.cancel(Some("12345")).unwrap(), 0);
        assert_eq!(r.cancel(Some("a")).unwrap(), 1);
        assert!(a.stopped() && !b.stopped());
        drop(a);
        assert_eq!(r.cancel(None).unwrap(), 1);
        assert!(b.stopped());
        assert!(!r.begin("a".into()).unwrap().stopped());
    }
}
