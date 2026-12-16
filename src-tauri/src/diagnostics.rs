//! Opt-in installed-application smoke check. Uses the real WebView IPC and an
//! explicitly selected, separate data directory; never starts a device task.
use crate::{core::Core, data_dir::Workspace, util};
use serde_json::Value;
use std::sync::Arc;
use tauri::Manager;

pub fn scheduler_check(core: &Arc<Core>) -> util::Result<Value> {
    let queued_id = util::id();
    let busy_id = util::id();
    let missed_id = util::id();
    let now = chrono::Utc::now();
    let schedule = |id: &str, due: chrono::DateTime<chrono::Utc>| {
        serde_json::json!({"id":id,"taskId":"diagnostic-never-run","deviceSerial":"diagnostic-never-run",
            "kind":"interval","intervalMinutes":60,"enabled":true,"nextRunAt":due.to_rfc3339()})
    };
    core.store.put(
        "run",
        &queued_id,
        &serde_json::json!({"id":queued_id,"scheduleId":busy_id,"status":"queued"}),
    )?;
    core.store.put(
        "schedule",
        &busy_id,
        &schedule(&busy_id, now - chrono::Duration::seconds(2)),
    )?;
    core.store.put(
        "schedule",
        &missed_id,
        &schedule(&missed_id, now - chrono::Duration::hours(1)),
    )?;
    let run_count = core.store.list("run")?.len();
    let workspace = Workspace::new(core.clone(), core.data.clone(), true);
    crate::schedule::spawn(&workspace);
    let result = (|| {
        let mut updated = false;
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let next = core.store.get("schedule", &missed_id)?;
            if chrono::DateTime::parse_from_rfc3339(util::s(&next, "nextRunAt"))
                .is_ok_and(|date| date > now)
            {
                updated = true;
                break;
            }
        }
        let busy = core.store.get("schedule", &busy_id)?;
        let missed = core.store.get("schedule", &missed_id)?;
        let no_new_runs = core.store.list("run")?.len() == run_count;
        let deduplicated =
            updated && no_new_runs && busy["lastError"].is_null() && busy["lastRunAt"].is_null();
        let missed_skipped = updated
            && no_new_runs
            && missed["lastError"].is_null()
            && missed["lastRunAt"].is_null();
        Ok(
            serde_json::json!({"deduplicated":deduplicated,"missedSkipped":missed_skipped,"fixture":"isolated queued record; no device inputs"}),
        )
    })();
    // Remove only the isolated diagnostic records, also on a failed check.
    let _guard = core.schedule_lock.lock().map_err(|e| e.to_string())?;
    let _ = core.store.delete("schedule", &busy_id);
    let _ = core.store.delete("schedule", &missed_id);
    let _ = core.store.delete("run", &queued_id);
    result
}

pub fn enabled() -> bool {
    std::env::args().any(|arg| arg == "--ipc-check")
        && std::env::var_os("AUTO_ROBOT_DATA_DIR").is_some()
}

#[tauri::command]
pub fn finish_ipc_check(
    app: tauri::AppHandle,
    state: tauri::State<'_, Arc<Workspace>>,
    report: Value,
) -> util::Result<()> {
    if !enabled() {
        return Err("原生诊断仅可通过 --ipc-check 和独立数据目录显式启用".into());
    }
    util::write_json(&state.current()?.data.join("ipc-report.json"), &report)?;
    state.shutdown();
    app.exit(if report["ok"] == true { 0 } else { 1 });
    Ok(())
}

pub fn page_loaded(webview: &tauri::Webview) {
    if !enabled() {
        return;
    }
    let _ = webview.eval(include_str!("ipc-check.js"));
}

pub fn arm_timeout(app: &tauri::AppHandle) {
    if !enabled() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(90));
        let state = app.state::<Arc<Workspace>>();
        let Ok(core) = state.current() else {
            return;
        };
        if !core.data.join("ipc-report.json").exists() {
            let _ = util::write_json(
                &core.data.join("ipc-report.json"),
                &serde_json::json!({"ok":false,"error":"WebView IPC diagnostic timed out"}),
            );
            state.shutdown();
            app.exit(1);
        }
    });
}
