//! Pluggable stack storage backends: local YAML or the Agentic HTTP API.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::agentic::{AgenticClient, AgenticEntry, AgenticError, AgenticResult};
use crate::stack::{self, RemoteStats, Task};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertPosition {
    Top,
    Next,
    Last,
}

impl InsertPosition {
    fn agentic_position(self) -> &'static str {
        match self {
            InsertPosition::Top => "top",
            InsertPosition::Next => "next",
            InsertPosition::Last => "last",
        }
    }
}

pub trait StackBackend: Send + Sync {
    fn kind(&self) -> &'static str;
    fn load(&self) -> Vec<Task>;
    fn cached(&self) -> Vec<Task> {
        self.load()
    }
    fn push(&self, text: &str, position: InsertPosition) -> Vec<Task>;
    fn pop(&self) -> Vec<Task>;
    fn reorder(&self, from_idx: usize, to_idx: usize) -> Vec<Task>;
    fn promote(&self, idx: usize) -> Vec<Task>;
    fn reorder_group(
        &self,
        from_indices: &HashSet<usize>,
        anchor_idx: usize,
        target_idx: usize,
    ) -> (Vec<Task>, HashMap<usize, usize>);
    fn update_text(&self, idx: usize, text: &str) -> Vec<Task>;
    fn update_description(&self, idx: usize, description: &str) -> Vec<Task>;
    fn remove_many(&self, indices: &HashSet<usize>) -> Vec<Task>;
    fn start_stream(&self, on_change: Arc<dyn Fn() + Send + Sync>);
}

pub struct LocalBackend;

impl LocalBackend {
    pub fn new() -> Self {
        LocalBackend
    }
}

impl StackBackend for LocalBackend {
    fn kind(&self) -> &'static str {
        "local"
    }

    fn load(&self) -> Vec<Task> {
        stack::load()
    }

    fn push(&self, text: &str, position: InsertPosition) -> Vec<Task> {
        match position {
            InsertPosition::Top => stack::push(text),
            InsertPosition::Next => stack::push_next(text),
            InsertPosition::Last => stack::push_last(text),
        }
    }

    fn pop(&self) -> Vec<Task> {
        stack::pop().1
    }

    fn reorder(&self, from_idx: usize, to_idx: usize) -> Vec<Task> {
        stack::reorder(from_idx, to_idx)
    }

    fn promote(&self, idx: usize) -> Vec<Task> {
        stack::promote(idx)
    }

    fn reorder_group(
        &self,
        from_indices: &HashSet<usize>,
        anchor_idx: usize,
        target_idx: usize,
    ) -> (Vec<Task>, HashMap<usize, usize>) {
        stack::reorder_group(from_indices, anchor_idx, target_idx)
    }

    fn update_text(&self, idx: usize, text: &str) -> Vec<Task> {
        stack::update_text(idx, text)
    }

    fn update_description(&self, idx: usize, description: &str) -> Vec<Task> {
        stack::update_description(idx, description)
    }

    fn remove_many(&self, indices: &HashSet<usize>) -> Vec<Task> {
        stack::remove_many(indices)
    }

    fn start_stream(&self, _on_change: Arc<dyn Fn() + Send + Sync>) {}
}

#[derive(Clone, Default)]
struct Snapshot {
    entries: Vec<AgenticEntry>,
    received_at: Option<Instant>,
}

pub struct AgenticBackend {
    client: AgenticClient,
    state: Arc<Mutex<Snapshot>>,
}

impl AgenticBackend {
    pub fn new(client: AgenticClient) -> Self {
        AgenticBackend {
            client,
            state: Arc::new(Mutex::new(Snapshot::default())),
        }
    }

    pub fn from_env() -> AgenticResult<Self> {
        Ok(Self::new(AgenticClient::from_env()?))
    }

    pub fn client(&self) -> &AgenticClient {
        &self.client
    }

    fn snapshot(&self) -> Snapshot {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn tasks_from_snapshot(snapshot: &Snapshot) -> Vec<Task> {
        let captured_at = snapshot.received_at.unwrap_or_else(Instant::now);
        snapshot
            .entries
            .iter()
            .map(|entry| entry_to_task(entry, captured_at))
            .collect()
    }

    fn set_entries(&self, entries: Vec<AgenticEntry>) -> Vec<Task> {
        let snapshot = Snapshot {
            entries,
            received_at: Some(Instant::now()),
        };
        let tasks = Self::tasks_from_snapshot(&snapshot);
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = snapshot;
        tasks
    }

    fn apply_result(&self, result: AgenticResult<Vec<AgenticEntry>>) -> Vec<Task> {
        match result {
            Ok(entries) => self.set_entries(entries),
            Err(err) => {
                self.log_error(&err);
                self.cached()
            }
        }
    }

    fn log_error(&self, err: &AgenticError) {
        eprintln!("task-stack: Agentic API error: {err}");
    }

    fn entry_id_at(&self, idx: usize) -> Option<String> {
        self.snapshot()
            .entries
            .get(idx)
            .map(|entry| entry.id.clone())
    }

    fn entry_id_at_refreshed(&self, idx: usize) -> Option<String> {
        if let Some(id) = self.entry_id_at(idx) {
            return Some(id);
        }
        let entries = match self.client.list_stack() {
            Ok(entries) => entries,
            Err(err) => {
                self.log_error(&err);
                return None;
            }
        };
        self.set_entries(entries);
        self.entry_id_at(idx)
    }
}

fn entry_to_task(entry: &AgenticEntry, captured_at: Instant) -> Task {
    let (title, description) = match &entry.task {
        Some(task) => {
            let title = if task.title.is_empty() {
                "Untitled task".to_string()
            } else {
                task.title.clone()
            };
            (title, task.description.clone())
        }
        None => ("Untitled task".to_string(), String::new()),
    };
    let parse = |value: &Option<String>| -> Option<stack::Timestamp> {
        value
            .as_deref()
            .and_then(stack::parse_timestamp_str)
    };
    Task {
        text: title,
        created_at: parse(&entry.created_at),
        deleted_at: parse(&entry.deleted_at),
        description,
        events: Vec::new(),
        remote: Some(RemoteStats {
            entry_id: entry.id.clone(),
            started_at: parse(&entry.started_at),
            last_current: parse(&entry.last_current),
            duration: entry.duration,
            execution_count: entry.execution_count,
            live: entry.is_current,
            captured_at,
        }),
    }
}

impl StackBackend for AgenticBackend {
    fn kind(&self) -> &'static str {
        "agentic"
    }

    fn load(&self) -> Vec<Task> {
        self.apply_result(self.client.list_stack())
    }

    fn cached(&self) -> Vec<Task> {
        let snapshot = self.snapshot();
        Self::tasks_from_snapshot(&snapshot)
    }

    fn push(&self, text: &str, position: InsertPosition) -> Vec<Task> {
        self.apply_result(self.client.push(text.trim(), position.agentic_position(), ""))
    }

    fn pop(&self) -> Vec<Task> {
        self.apply_result(self.client.pop_stack())
    }

    fn reorder(&self, from_idx: usize, to_idx: usize) -> Vec<Task> {
        if from_idx == to_idx {
            return self.cached();
        }
        let Some(entry_id) = self.entry_id_at_refreshed(from_idx) else {
            return self.cached();
        };
        self.apply_result(self.client.reorder(&entry_id, to_idx))
    }

    fn promote(&self, idx: usize) -> Vec<Task> {
        let Some(entry_id) = self.entry_id_at_refreshed(idx) else {
            return self.cached();
        };
        self.apply_result(self.client.promote(&entry_id))
    }

    fn reorder_group(
        &self,
        from_indices: &HashSet<usize>,
        anchor_idx: usize,
        target_idx: usize,
    ) -> (Vec<Task>, HashMap<usize, usize>) {
        let snapshot = self.snapshot();
        let n = snapshot.entries.len();
        let identity = || (0..n).map(|i| (i, i)).collect::<HashMap<_, _>>();
        let valid: HashSet<usize> = from_indices
            .iter()
            .copied()
            .filter(|&i| i < n)
            .collect();
        if valid.is_empty() || !valid.contains(&anchor_idx) || target_idx >= n {
            return (Self::tasks_from_snapshot(&snapshot), identity());
        }
        let mut block_indices: Vec<usize> = valid.iter().copied().collect();
        block_indices.sort_unstable();
        let anchor_offset = block_indices
            .iter()
            .position(|&i| i == anchor_idx)
            .expect("anchor is valid");
        let remaining_indices: Vec<usize> = (0..n).filter(|i| !valid.contains(i)).collect();
        let insert_at = (target_idx as isize - anchor_offset as isize)
            .clamp(0, remaining_indices.len() as isize) as usize;
        let mut new_order: Vec<usize> = Vec::with_capacity(n);
        new_order.extend_from_slice(&remaining_indices[..insert_at]);
        new_order.extend_from_slice(&block_indices);
        new_order.extend_from_slice(&remaining_indices[insert_at..]);
        if new_order.iter().copied().eq(0..n) {
            return (Self::tasks_from_snapshot(&snapshot), identity());
        }
        let mut new_index: HashMap<usize, usize> = HashMap::new();
        for (offset, &old_idx) in block_indices.iter().enumerate() {
            new_index.insert(old_idx, insert_at + offset);
        }
        for (offset, &old_idx) in remaining_indices.iter().enumerate() {
            if offset < insert_at {
                new_index.insert(old_idx, offset);
            } else {
                new_index.insert(old_idx, offset + block_indices.len());
            }
        }

        let current_ids: Vec<String> = snapshot
            .entries
            .iter()
            .map(|entry| entry.id.clone())
            .collect();
        let desired_ids: Vec<String> = new_order
            .iter()
            .map(|&old_idx| current_ids[old_idx].clone())
            .collect();
        let mut ids = current_ids.clone();
        let mut tasks = Self::tasks_from_snapshot(&snapshot);
        for (target, wanted) in desired_ids.iter().enumerate() {
            if ids.get(target) == Some(wanted) {
                continue;
            }
            let Some(source) = ids.iter().position(|id| id == wanted) else {
                continue;
            };
            match self.client.reorder(wanted, target) {
                Ok(entries) => {
                    ids.remove(source);
                    ids.insert(target, wanted.clone());
                    tasks = self.set_entries(entries);
                }
                Err(err) => {
                    self.log_error(&err);
                    let _ = self.load();
                    return (self.cached(), identity());
                }
            }
        }
        (tasks, new_index)
    }

    fn update_text(&self, idx: usize, text: &str) -> Vec<Task> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return self.cached();
        }
        let Some(entry_id) = self.entry_id_at_refreshed(idx) else {
            return self.cached();
        };
        self.apply_result(self.client.update_entry(&entry_id, Some(trimmed), None))
    }

    fn update_description(&self, idx: usize, description: &str) -> Vec<Task> {
        let Some(entry_id) = self.entry_id_at_refreshed(idx) else {
            return self.cached();
        };
        self.apply_result(self.client.update_entry(&entry_id, None, Some(description)))
    }

    fn remove_many(&self, indices: &HashSet<usize>) -> Vec<Task> {
        let snapshot = self.snapshot();
        let mut valid: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&idx| idx < snapshot.entries.len())
            .collect();
        if valid.is_empty() {
            return Self::tasks_from_snapshot(&snapshot);
        }
        valid.sort_unstable_by(|a, b| b.cmp(a));
        let ids: Vec<String> = valid
            .iter()
            .map(|&idx| snapshot.entries[idx].id.clone())
            .collect();
        for id in &ids {
            if let Err(err) = self.client.remove(id) {
                self.log_error(&err);
            }
        }
        self.load()
    }

    fn start_stream(&self, on_change: Arc<dyn Fn() + Send + Sync>) {
        let client = self.client.clone();
        let state = Arc::clone(&self.state);
        thread::spawn(move || loop {
            let state_for_stream = Arc::clone(&state);
            let on_change_for_stream = Arc::clone(&on_change);
            let result = client.stream_stack(move |entries| {
                {
                    let mut snapshot =
                        state_for_stream.lock().unwrap_or_else(|e| e.into_inner());
                    snapshot.entries = entries;
                    snapshot.received_at = Some(Instant::now());
                }
                on_change_for_stream();
            });
            if let Err(err) = result {
                eprintln!("task-stack: Agentic stack stream error: {err}");
            }
            thread::sleep(Duration::from_secs(30));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agentic::AgenticTask;

    fn entry(id: &str, title: &str, current: bool) -> AgenticEntry {
        AgenticEntry {
            id: id.to_string(),
            task_id: format!("task-{id}"),
            task: Some(AgenticTask {
                id: format!("task-{id}"),
                title: title.to_string(),
                description: String::new(),
            }),
            position: 0,
            is_current: current,
            created_at: Some("2026-05-01T10:00:00+00:00".to_string()),
            deleted_at: None,
            started_at: Some("2026-05-01T10:00:00+00:00".to_string()),
            last_current: Some("2026-05-01T10:05:00+00:00".to_string()),
            duration: 300.0,
            execution_count: 2,
        }
    }

    #[test]
    fn maps_agentic_stats_onto_task() {
        let e = entry("e1", "Write docs", true);
        let task = entry_to_task(&e, Instant::now());
        assert_eq!(task.text, "Write docs");
        assert_eq!(task.execution_count(), 2);
        assert_eq!(task.duration(), 300.0);
        assert_eq!(task.backend_id(), Some("e1"));
        assert_eq!(task.started_at().unwrap().to_rfc3339(), "2026-05-01T10:00:00+00:00");
        assert_eq!(task.last_current().unwrap().to_rfc3339(), "2026-05-01T10:05:00+00:00");
        assert!(task.live_duration(stack::parse_timestamp_str("2026-05-01T10:05:00+00:00").unwrap()) >= 300.0);
    }
}
