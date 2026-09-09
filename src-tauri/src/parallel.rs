//! Shared run accounting, branch visibility and reentrant device ownership.
use crate::{core::Core, util::Result};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
};

#[derive(Default)]
pub struct Shared {
    pub steps: AtomicU64,
    pub consumables: AtomicU64,
    pub revision: AtomicU64,
    pub target: Mutex<String>,
    pub fatal: Mutex<Option<String>>,
    activities: Mutex<BTreeMap<String, Value>>,
    device: Mutex<Option<(String, usize)>>,
}

impl Shared {
    pub fn activity(
        &self,
        core: &Core,
        run: &str,
        key: &str,
        patch: Value,
        paused: bool,
    ) -> Result<()> {
        // Serialize the complete snapshot with its persistence/event emission.
        let mut activities = self.activities.lock().map_err(|e| e.to_string())?;
        let value = activities
            .entry(key.into())
            .or_insert_with(|| json!({"id":key}));
        for (name, field) in patch.as_object().ok_or("分支状态无效")? {
            value[name] = field.clone();
        }
        let active: Vec<_> = activities
            .values()
            .filter(|v| ["running", "waitingDevice"].contains(&v["status"].as_str().unwrap_or("")))
            .collect();
        let settled = activities.values().all(|v| {
            !["running", "waitingDevice", "pending"].contains(&v["status"].as_str().unwrap_or(""))
        });
        let status = if paused && settled {
            "paused"
        } else if paused {
            "pausing"
        } else {
            "running"
        };
        core.update_run(run, json!({"status":status,"activities":activities.values().collect::<Vec<_>>(),"currentNodeIds":active.iter().filter_map(|v| v["nodeId"].as_str()).collect::<Vec<_>>(),"currentNodeId":active.first().and_then(|v| v["nodeId"].as_str()),"steps":self.steps.load(Ordering::SeqCst)}))?;
        Ok(())
    }

    pub fn finish(&self, core: &Core, run: &str, status: &str) -> Result<()> {
        let mut activities = self.activities.lock().map_err(|e| e.to_string())?;
        for (key, activity) in activities.iter_mut() {
            if key == "main"
                || !["completed", "failed", "cancelled"]
                    .contains(&activity["status"].as_str().unwrap_or(""))
            {
                activity["status"] = json!(if status == "completed" {
                    "completed"
                } else if key == "main" {
                    status
                } else {
                    "cancelled"
                });
            }
        }
        core.update_run(
            run,
            json!({"activities":activities.values().collect::<Vec<_>>()}),
        )?;
        Ok(())
    }

    pub fn clear_branches(&self) {
        if let Ok(mut activities) = self.activities.lock() {
            activities.retain(|key, _| key == "main");
        }
    }

    pub fn has_branch(&self, key: &str) -> bool {
        self.activities
            .lock()
            .is_ok_and(|items| items.get(key).is_some_and(|v| v["status"] == "paused"))
    }

    pub fn check_step(&self, key: &str) -> Result<()> {
        if let Some((owner, _)) = self.device.lock().map_err(|e| e.to_string())?.as_ref() {
            if owner != key {
                return Err("另一分支持有设备独占权限，请先单步该分支或继续整个任务".into());
            }
        }
        if !self.has_branch(key) {
            return Err("请选择当前已暂停的分支".into());
        }
        Ok(())
    }

    pub fn lease(self: &Arc<Self>, key: &str) -> Result<Option<DeviceLease>> {
        let mut device = self.device.lock().map_err(|e| e.to_string())?;
        match device.as_mut() {
            Some((owner, count)) if owner == key => *count += 1,
            None => *device = Some((key.into(), 1)),
            _ => return Ok(None),
        }
        Ok(Some(DeviceLease {
            shared: self.clone(),
        }))
    }
}

pub struct DeviceLease {
    shared: Arc<Shared>,
}
impl Drop for DeviceLease {
    fn drop(&mut self) {
        if let Ok(mut device) = self.shared.device.lock() {
            if let Some((_, count)) = device.as_mut() {
                *count -= 1;
                if *count == 0 {
                    *device = None;
                }
            }
        }
    }
}
