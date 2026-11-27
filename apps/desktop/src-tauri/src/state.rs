//! Shared application state: background task progress.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

/// Progress of a long running operation (surface scan, import, rebalance).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskProgress {
    pub id: String,
    pub label: String,
    pub done: usize,
    pub total: usize,
    pub bytes: u64,
    pub finished: bool,
    pub error: Option<String>,
    pub result: Option<serde_json::Value>,
}

impl TaskProgress {
    pub fn percent(&self) -> f64 {
        if self.total == 0 {
            if self.finished {
                100.0
            } else {
                0.0
            }
        } else {
            (self.done as f64 / self.total as f64 * 100.0).clamp(0.0, 100.0)
        }
    }
}

#[derive(Default)]
pub struct AppState {
    pub tasks: Mutex<HashMap<String, TaskProgress>>,
}

impl AppState {
    pub fn set(&self, task: TaskProgress) {
        if let Ok(mut map) = self.tasks.lock() {
            map.insert(task.id.clone(), task);
        }
    }

    pub fn update<F: FnOnce(&mut TaskProgress)>(&self, id: &str, f: F) {
        if let Ok(mut map) = self.tasks.lock() {
            if let Some(t) = map.get_mut(id) {
                f(t);
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<TaskProgress> {
        self.tasks.lock().ok().and_then(|m| m.get(id).cloned())
    }
}
