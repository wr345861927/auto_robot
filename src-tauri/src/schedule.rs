use crate::{
    core::Core,
    data_dir::Workspace,
    runtime,
    util::{self, arr, b, n, s, Result},
};
use chrono::{DateTime, Datelike, Local, LocalResult, NaiveTime, TimeZone, Timelike};
use serde_json::{json, Value};
use std::{
    sync::{atomic::Ordering, Arc},
    thread,
    time::{Duration, Instant},
};
pub fn next(schedule: &Value, after: DateTime<Local>) -> Option<DateTime<Local>> {
    if !b(schedule, "enabled") {
        return None;
    }
    if s(schedule, "kind") == "interval" {
        return Some(
            after + chrono::Duration::minutes(n(schedule, "intervalMinutes", 60.0).max(1.0) as i64),
        );
    }
    let time = NaiveTime::parse_from_str(s(schedule, "time"), "%H:%M").ok()?;
    for day in 0..=8 {
        let date = after.date_naive() + chrono::Duration::days(day);
        if s(schedule, "kind") == "weekly"
            && !arr(schedule, "weekdays")
                .iter()
                .any(|v| v.as_u64() == Some(date.weekday().number_from_monday() as u64))
        {
            continue;
        }
        let naive = date.and_hms_opt(time.hour(), time.minute(), 0)?;
        let candidate = match Local.from_local_datetime(&naive) {
            LocalResult::Single(d) => Some(d),
            LocalResult::Ambiguous(a, b) => Some(a.min(b)),
            LocalResult::None => None,
        };
        if let Some(candidate) = candidate {
            if candidate > after {
                return Some(candidate);
            }
        }
    }
    None
}
pub fn save(core: &Core, mut schedule: Value) -> Result<()> {
    if !schedule.is_object() {
        return Err("计划必须为对象".into());
    }
    let _guard = core.schedule_lock.lock().map_err(|e| e.to_string())?;
    if s(&schedule, "id").is_empty() {
        schedule["id"] = json!(util::id());
    }
    core.store.get("task", s(&schedule, "taskId"))?;
    if s(&schedule, "deviceSerial").is_empty() {
        return Err("请选择计划执行设备".into());
    }
    match s(&schedule, "kind") {
        "interval" => {
            if !(1.0..=525600.0).contains(&n(&schedule, "intervalMinutes", 0.0)) {
                return Err("计划间隔必须为 1–525600 分钟".into());
            }
        }
        "daily" | "weekly" => {
            NaiveTime::parse_from_str(s(&schedule, "time"), "%H:%M")
                .map_err(|_| "计划时间应为 HH:mm")?;
            if s(&schedule, "kind") == "weekly"
                && (arr(&schedule, "weekdays").is_empty()
                    || arr(&schedule, "weekdays")
                        .iter()
                        .any(|v| !v.as_u64().is_some_and(|v| (1..=7).contains(&v))))
            {
                return Err("请选择有效的星期（1–7）".into());
            }
        }
        _ => return Err("计划类型无效".into()),
    }
    schedule["nextRunAt"] = next(&schedule, Local::now())
        .map(|d| json!(d.to_rfc3339()))
        .unwrap_or(Value::Null);
    core.store.put("schedule", s(&schedule, "id"), &schedule)
}
pub fn spawn(workspace: &Arc<Workspace>) {
    let weak = Arc::downgrade(workspace);
    thread::spawn(move || {
        let mut last = Instant::now();
        let mut cleanup = Instant::now();
        loop {
            thread::sleep(Duration::from_secs(1));
            let Some(workspace) = weak.upgrade() else {
                return;
            };
            let Ok(core) = workspace.current() else {
                // 迁移期间不触发计划，也不清理正在复制的文件。
                continue;
            };
            if core.exiting.load(Ordering::SeqCst) {
                return;
            }
            let now = Local::now();
            let gap = last.elapsed();
            last = Instant::now();
            for previous in core.store.list("schedule").unwrap_or_default() {
                let Ok(_guard) = core.schedule_lock.lock() else {
                    continue;
                };
                let Ok(mut schedule) = core.store.get("schedule", s(&previous, "id")) else {
                    continue;
                };
                if !b(&schedule, "enabled") {
                    continue;
                }
                let due = DateTime::parse_from_rfc3339(s(&schedule, "nextRunAt")).ok();
                if due.is_none() {
                    schedule["nextRunAt"] = next(&schedule, now)
                        .map(|d| json!(d.to_rfc3339()))
                        .unwrap_or(Value::Null);
                    let _ = core.store.put("schedule", s(&schedule, "id"), &schedule);
                    continue;
                }
                let due = due.unwrap();
                if due > now {
                    continue;
                }
                let late = (now.with_timezone(&chrono::Utc) - due.with_timezone(&chrono::Utc))
                    .num_seconds();
                let busy = core.store.list("run").unwrap_or_default().iter().any(|r| {
                    s(r, "scheduleId") == s(&schedule, "id")
                        && ["queued", "running", "pausing", "paused"].contains(&s(r, "status"))
                });
                if gap < Duration::from_secs(10) && late <= 10 && !busy {
                    let result = runtime::start(
                        &core,
                        s(&schedule, "taskId"),
                        s(&schedule, "deviceSerial"),
                        false,
                    );
                    match result {
                        Ok(run) => {
                            let _ = core.update_run(&run, json!({"scheduleId":schedule["id"]}));
                            schedule["lastRunAt"] = json!(util::now());
                            schedule["lastError"] = Value::Null;
                        }
                        Err(error) => {
                            schedule["lastError"] = json!(error);
                            core.emit(
                                "schedule-error",
                                json!({"scheduleId":schedule["id"],"error":schedule["lastError"]}),
                            );
                        }
                    }
                }
                schedule["nextRunAt"] = next(&schedule, now)
                    .map(|d| json!(d.to_rfc3339()))
                    .unwrap_or(Value::Null);
                let _ = core.store.put("schedule", s(&schedule, "id"), &schedule);
            }
            if cleanup.elapsed() > Duration::from_secs(3600) {
                let _ = core.cleanup();
                cleanup = Instant::now();
            }
        }
    });
}
