//! YAML-backed task store with soft deletes and session events.
//!
//! Port of `task_stack.stack` from the Python implementation. Active tasks
//! live in `~/.task-stack.yaml`; soft-deleted tasks live in
//! `~/.task-stack.history.yaml`.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use chrono::{
    DateTime, Datelike, FixedOffset, Local, NaiveDate, NaiveDateTime, SecondsFormat, Timelike,
};
use serde_yaml::{Mapping, Value};

pub type Timestamp = DateTime<FixedOffset>;

fn home() -> PathBuf {
    // Match the other platforms and make the location easy to isolate in tests.
    if let Some(home) = std::env::var_os("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home);
        }
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn stack_file() -> PathBuf {
    home().join(".task-stack.yaml")
}

fn stack_tmp() -> PathBuf {
    home().join(".task-stack.yaml.tmp")
}

pub fn history_file() -> PathBuf {
    home().join(".task-stack.history.yaml")
}

fn history_tmp() -> PathBuf {
    home().join(".task-stack.history.yaml.tmp")
}

fn now_local() -> Timestamp {
    Local::now().fixed_offset()
}

fn format_iso(dt: &Timestamp) -> String {
    let nanos = dt.timestamp_subsec_nanos();
    let micros = nanos - (nanos % 1_000);
    let adjusted = dt.with_nanosecond(micros).unwrap_or(*dt);
    if micros == 0 {
        adjusted.to_rfc3339_opts(SecondsFormat::Secs, false)
    } else {
        adjusted.to_rfc3339_opts(SecondsFormat::Micros, false)
    }
}

fn parse_timestamp(value: Option<&Value>) -> Option<Timestamp> {
    let s = value?.as_str()?;
    if s.is_empty() {
        return None;
    }
    parse_timestamp_str(s)
}

/// Parse the timestamp formats Python's `datetime.fromisoformat` accepts in
/// the files this app writes. Naive timestamps are treated as UTC.
pub fn parse_timestamp_str(s: &str) -> Option<Timestamp> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt);
    }
    const OFFSET_FORMATS: [&str; 6] = [
        "%Y-%m-%dT%H:%M:%S%.f%z",
        "%Y-%m-%d %H:%M:%S%.f%z",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
    ];
    for fmt in OFFSET_FORMATS {
        if let Ok(dt) = DateTime::parse_from_str(trimmed, fmt) {
            return Some(dt);
        }
        if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, fmt) {
            return Some(naive.and_utc().fixed_offset());
        }
    }
    if let Ok(date) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        let naive = date.and_hms_opt(0, 0, 0)?;
        return Some(naive.and_utc().fixed_offset());
    }
    // Offsets written as +0000 without a colon for the explicit T/space forms.
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f%:z",
        "%Y-%m-%d %H:%M:%S%.f%:z",
        "%Y-%m-%dT%H:%M:%S%:z",
        "%Y-%m-%d %H:%M:%S%:z",
    ] {
        if let Ok(dt) = DateTime::parse_from_str(trimmed, fmt) {
            return Some(dt);
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
}

impl Event {
    pub fn new(started_at: Timestamp, ended_at: Option<Timestamp>) -> Self {
        Event {
            started_at,
            ended_at,
        }
    }

    pub fn to_value(&self) -> Value {
        let mut m = Mapping::new();
        m.insert(
            Value::from("started_at"),
            Value::from(format_iso(&self.started_at)),
        );
        if let Some(ended) = &self.ended_at {
            m.insert(Value::from("ended_at"), Value::from(format_iso(ended)));
        }
        Value::Mapping(m)
    }

    pub fn from_value(value: &Value) -> Option<Self> {
        let m = value.as_mapping()?;
        let started = parse_timestamp(m.get(Value::from("started_at")))?;
        let ended = parse_timestamp(m.get(Value::from("ended_at")));
        Some(Event {
            started_at: started,
            ended_at: ended,
        })
    }
}

/// Session stats supplied by a remote backend. Local tasks derive the same
/// values from their stored events.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteStats {
    pub entry_id: String,
    pub started_at: Option<Timestamp>,
    pub last_current: Option<Timestamp>,
    pub duration: f64,
    pub execution_count: usize,
    /// The remote entry is at position 0 with an open session.
    pub live: bool,
    /// When the snapshot carrying these stats arrived.
    pub captured_at: Instant,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub text: String,
    pub created_at: Option<Timestamp>,
    pub deleted_at: Option<Timestamp>,
    pub description: String,
    pub events: Vec<Event>,
    pub remote: Option<RemoteStats>,
}

impl Task {
    pub fn new(text: impl Into<String>, created_at: Option<Timestamp>) -> Self {
        Task {
            text: text.into(),
            created_at,
            deleted_at: None,
            description: String::new(),
            events: Vec::new(),
            remote: None,
        }
    }

    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    pub fn backend_id(&self) -> Option<&str> {
        self.remote.as_ref().map(|r| r.entry_id.as_str())
    }

    pub fn started_at(&self) -> Option<Timestamp> {
        if let Some(remote) = &self.remote {
            return remote.started_at;
        }
        self.events.first().map(|e| e.started_at)
    }

    pub fn last_current(&self) -> Option<Timestamp> {
        if let Some(remote) = &self.remote {
            return remote.last_current;
        }
        let last = self.events.last()?;
        Some(last.ended_at.unwrap_or(last.started_at))
    }

    /// Sum of `ended_at - started_at` across all closed events, in seconds.
    pub fn duration(&self) -> f64 {
        if let Some(remote) = &self.remote {
            return remote.duration;
        }
        let mut total = 0.0;
        for event in &self.events {
            if let Some(ended) = event.ended_at {
                let elapsed = (ended - event.started_at).num_microseconds().unwrap_or_else(|| {
                    ((ended - event.started_at).num_milliseconds() as f64 * 1000.0) as i64
                }) as f64
                    / 1_000_000.0;
                if elapsed > 0.0 {
                    total += elapsed;
                }
            }
        }
        total
    }

    pub fn execution_count(&self) -> usize {
        if let Some(remote) = &self.remote {
            return remote.execution_count;
        }
        self.events.len()
    }

    pub fn mark_current(&mut self, now: Timestamp) {
        self.events.push(Event::new(now, None));
    }

    pub fn end_current_stint(&mut self, now: Timestamp) {
        let Some(last) = self.events.last_mut() else {
            return;
        };
        if last.ended_at.is_some() {
            return;
        }
        last.ended_at = Some(now);
    }

    /// Closed-event duration plus the live stint for the current task.
    pub fn live_duration(&self, now: Timestamp) -> f64 {
        if let Some(remote) = &self.remote {
            let mut total = remote.duration;
            if remote.live {
                let elapsed = remote.captured_at.elapsed().as_secs_f64();
                if elapsed > 0.0 {
                    total += elapsed;
                }
            }
            return total;
        }
        let mut total = self.duration();
        if let Some(last) = self.events.last() {
            if last.ended_at.is_none() {
                let elapsed = (now - last.started_at).num_microseconds().unwrap_or(0) as f64
                    / 1_000_000.0;
                if elapsed > 0.0 {
                    total += elapsed;
                }
            }
        }
        total
    }

    pub fn to_value(&self) -> Value {
        let mut m = Mapping::new();
        m.insert(Value::from("text"), Value::from(self.text.clone()));
        if let Some(created) = &self.created_at {
            m.insert(
                Value::from("created_at"),
                Value::from(format_iso(created)),
            );
        }
        if let Some(deleted) = &self.deleted_at {
            m.insert(
                Value::from("deleted_at"),
                Value::from(format_iso(deleted)),
            );
        }
        if !self.description.is_empty() {
            m.insert(
                Value::from("description"),
                Value::from(self.description.clone()),
            );
        }
        if !self.events.is_empty() {
            m.insert(
                Value::from("events"),
                Value::Sequence(self.events.iter().map(Event::to_value).collect()),
            );
        }
        Value::Mapping(m)
    }

    pub fn from_value(value: &Value) -> Option<Self> {
        let m = value.as_mapping()?;
        let text = m.get(Value::from("text"))?.as_str()?.to_string();

        let mut events = Vec::new();
        if let Some(Value::Sequence(raw_events)) = m.get(Value::from("events")) {
            for ev in raw_events {
                if let Some(parsed) = Event::from_value(ev) {
                    events.push(parsed);
                }
            }
        }

        if events.is_empty() {
            if let Some(legacy_started) = parse_timestamp(m.get(Value::from("started_at"))) {
                let legacy_last_current = parse_timestamp(m.get(Value::from("last_current")));
                events.push(Event::new(legacy_started, legacy_last_current));
            }
        }

        let description = m
            .get(Value::from("description"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        Some(Task {
            text,
            created_at: parse_timestamp(m.get(Value::from("created_at"))),
            deleted_at: parse_timestamp(m.get(Value::from("deleted_at"))),
            description,
            events,
            remote: None,
        })
    }
}

fn parse_tasks(data: &Value) -> Vec<Task> {
    let Some(seq) = data.as_sequence() else {
        return Vec::new();
    };
    seq.iter().filter_map(Task::from_value).collect()
}

fn is_plain_safe(s: &str) -> bool {
    if s.is_empty() || s.trim() != s {
        return false;
    }
    if s.chars().any(|c| {
        !(c.is_alphanumeric() || c == ' ' || c == '.' || c == '_' || c == '-' || c == '/' || c == '(' || c == ')')
    }) {
        return false;
    }
    if !s.chars().next().is_some_and(|c| c.is_alphanumeric()) {
        return false;
    }
    // Avoid YAML 1.1 booleans/null markers and numeric/timestamp scalars.
    let lower = s.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "y" | "n"
    ) {
        return false;
    }
    if s.parse::<f64>().is_ok() {
        return false;
    }
    if !s.chars().any(|c| c.is_alphabetic()) {
        return false;
    }
    // Date-like strings such as 2026-05-01 are parsed as timestamps by PyYAML.
    let bytes = s.as_bytes();
    if bytes.len() >= 8
        && bytes[0].is_ascii_digit()
        && bytes[1].is_ascii_digit()
        && bytes[2].is_ascii_digit()
        && bytes[3].is_ascii_digit()
        && bytes[4] == b'-'
    {
        return false;
    }
    true
}

fn yaml_scalar(s: &str) -> String {
    if is_plain_safe(s) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn dump(tasks: &[Task]) -> String {
    if tasks.is_empty() {
        return "[]\n".to_string();
    }
    let mut out = String::new();
    for task in tasks {
        out.push_str("- text: ");
        out.push_str(&yaml_scalar(&task.text));
        out.push('\n');
        if let Some(created) = &task.created_at {
            out.push_str("  created_at: '");
            out.push_str(&format_iso(created));
            out.push_str("'\n");
        }
        if let Some(deleted) = &task.deleted_at {
            out.push_str("  deleted_at: '");
            out.push_str(&format_iso(deleted));
            out.push_str("'\n");
        }
        if !task.description.is_empty() {
            out.push_str("  description: ");
            out.push_str(&yaml_scalar(&task.description));
            out.push('\n');
        }
        if !task.events.is_empty() {
            out.push_str("  events:\n");
            for event in &task.events {
                out.push_str("  - started_at: '");
                out.push_str(&format_iso(&event.started_at));
                out.push_str("'\n");
                if let Some(ended) = &event.ended_at {
                    out.push_str("    ended_at: '");
                    out.push_str(&format_iso(ended));
                    out.push_str("'\n");
                }
            }
        }
    }
    out
}

fn write_atomic(tmp: &Path, dest: &Path, data: &str) -> std::io::Result<()> {
    fs::write(tmp, data)?;
    fs::rename(tmp, dest)?;
    Ok(())
}

fn load_history_from(history: &Path) -> Vec<Task> {
    let Ok(text) = fs::read_to_string(history) else {
        return Vec::new();
    };
    match serde_yaml::from_str::<Value>(&text) {
        Ok(value) => parse_tasks(&value),
        Err(_) => Vec::new(),
    }
}

fn save_active_to(dest: &Path, tmp: &Path, tasks: &[Task]) {
    let data = dump(tasks);
    let _ = write_atomic(tmp, dest, &data);
}

fn save_history_to(dest: &Path, tmp: &Path, tasks: &[Task]) {
    let data = dump(tasks);
    let _ = write_atomic(tmp, dest, &data);
}

fn migrate_durations(tasks: &mut [Task]) -> bool {
    let mut changed = false;
    let mut active_idx = 0usize;
    for task in tasks {
        let is_row_zero_active = !task.is_deleted() && active_idx == 0;
        if !task.is_deleted() {
            active_idx += 1;
        }
        if is_row_zero_active || !task.events.is_empty() {
            continue;
        }
        if let Some(started) = task.started_at() {
            let ended = task.last_current();
            task.events = vec![Event::new(started, ended)];
            changed = true;
        }
    }
    changed
}

fn load_active_from(
    active_file: &Path,
    active_tmp: &Path,
    history_file: &Path,
    history_tmp: &Path,
) -> Vec<Task> {
    if !active_file.exists() {
        // Migrate the legacy JSON stack file to YAML once, keeping a backup.
        if let Some(parent) = active_file.parent() {
            let legacy = parent.join(".task-stack.json");
            if legacy.exists() {
                if let Ok(text) = fs::read_to_string(&legacy) {
                    if let Ok(value) = serde_yaml::from_str::<Value>(&text) {
                        let tasks = parse_tasks(&value);
                        let active: Vec<Task> = tasks
                            .iter()
                            .filter(|t| !t.is_deleted())
                            .cloned()
                            .collect();
                        let deleted: Vec<Task> =
                            tasks.into_iter().filter(Task::is_deleted).collect();
                        if !deleted.is_empty() {
                            let mut history = load_history_from(history_file);
                            history.extend(deleted);
                            save_history_to(history_file, history_tmp, &history);
                        }
                        save_active_to(active_file, active_tmp, &active);
                        let backup = parent.join(".task-stack.json.bak");
                        let _ = fs::rename(&legacy, backup);
                        return active;
                    }
                }
            }
        }
        return Vec::new();
    }
    let Ok(text) = fs::read_to_string(active_file) else {
        return Vec::new();
    };
    let Ok(value) = serde_yaml::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let all_tasks = parse_tasks(&value);
    let mut active: Vec<Task> = all_tasks
        .iter()
        .filter(|t| !t.is_deleted())
        .cloned()
        .collect();
    let inline_deleted: Vec<Task> = all_tasks
        .into_iter()
        .filter(Task::is_deleted)
        .collect();

    let duration_changed = migrate_durations(&mut active);

    if !inline_deleted.is_empty() {
        let mut history = load_history_from(history_file);
        history.extend(inline_deleted);
        save_history_to(history_file, history_tmp, &history);
        save_active_to(active_file, active_tmp, &active);
    } else if duration_changed {
        save_active_to(active_file, active_tmp, &active);
    }

    active
}

pub fn load() -> Vec<Task> {
    load_active_from(&stack_file(), &stack_tmp(), &history_file(), &history_tmp())
}

pub fn save(tasks: &[Task]) {
    save_active_to(&stack_file(), &stack_tmp(), tasks);
}

pub fn deleted() -> Vec<Task> {
    let mut history = load_history_from(&history_file());
    history.sort_by_key(|t| {
        t.deleted_at
            .map(|d| d.timestamp_micros())
            .unwrap_or(i64::MIN)
    });
    history
}

fn commit(mut active: Vec<Task>, now: Timestamp) -> Vec<Task> {
    let _ = now;
    save(&active);
    active.shrink_to_fit();
    active
}

pub fn push_at(text: &str, now: Timestamp) -> Vec<Task> {
    let mut active = load();
    if let Some(first) = active.first_mut() {
        first.end_current_stint(now);
    }
    let mut task = Task::new(text.trim(), Some(now));
    task.mark_current(now);
    active.insert(0, task);
    commit(active, now)
}

pub fn push(text: &str) -> Vec<Task> {
    push_at(text, now_local())
}

pub fn push_next_at(text: &str, now: Timestamp) -> Vec<Task> {
    let mut active = load();
    let mut task = Task::new(text.trim(), Some(now));
    if active.is_empty() {
        task.mark_current(now);
        active.insert(0, task);
    } else {
        active.insert(1, task);
    }
    commit(active, now)
}

pub fn push_next(text: &str) -> Vec<Task> {
    push_next_at(text, now_local())
}

pub fn push_last_at(text: &str, now: Timestamp) -> Vec<Task> {
    let mut active = load();
    let mut task = Task::new(text.trim(), Some(now));
    if active.is_empty() {
        task.mark_current(now);
    }
    active.push(task);
    commit(active, now)
}

pub fn push_last(text: &str) -> Vec<Task> {
    push_last_at(text, now_local())
}

pub fn pop_at(now: Timestamp) -> (Option<Task>, Vec<Task>) {
    let mut active = load();
    if active.is_empty() {
        return (None, Vec::new());
    }
    let mut removed = active.remove(0);
    removed.end_current_stint(now);
    removed.deleted_at = Some(now);

    let mut history = load_history_from(&history_file());
    history.push(removed.clone());
    save_history_to(&history_file(), &history_tmp(), &history);

    if let Some(first) = active.first_mut() {
        first.mark_current(now);
    }
    let saved = commit(active, now);
    (Some(removed), saved)
}

pub fn pop() -> (Option<Task>, Vec<Task>) {
    pop_at(now_local())
}

pub fn reorder_at(from_idx: usize, to_idx: usize, now: Timestamp) -> Vec<Task> {
    let mut active = load();
    if from_idx == to_idx || from_idx >= active.len() || to_idx >= active.len() {
        return active;
    }
    let head_changes = from_idx == 0 || to_idx == 0;
    if head_changes {
        if let Some(first) = active.first_mut() {
            first.end_current_stint(now);
        }
    }
    let task = active.remove(from_idx);
    active.insert(to_idx, task);
    if head_changes {
        if let Some(first) = active.first_mut() {
            first.mark_current(now);
        }
    }
    commit(active, now)
}

pub fn reorder(from_idx: usize, to_idx: usize) -> Vec<Task> {
    reorder_at(from_idx, to_idx, now_local())
}

pub fn promote_at(idx: usize, now: Timestamp) -> Vec<Task> {
    reorder_at(idx, 0, now)
}

pub fn promote(idx: usize) -> Vec<Task> {
    reorder_at(idx, 0, now_local())
}

/// Move a group of tasks together, preserving their relative order.
///
/// Returns the new active list and a mapping from every old index in the
/// active list to its new index.
pub fn reorder_group_at(
    from_indices: &HashSet<usize>,
    anchor_idx: usize,
    target_idx: usize,
    now: Timestamp,
) -> (Vec<Task>, HashMap<usize, usize>) {
    let mut active = load();
    let n = active.len();
    let identity = || (0..n).map(|i| (i, i)).collect::<HashMap<_, _>>();
    let valid: HashSet<usize> = from_indices
        .iter()
        .copied()
        .filter(|&i| i < n)
        .collect();
    if valid.is_empty() || !valid.contains(&anchor_idx) || target_idx >= n {
        return (active, identity());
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
        return (active, identity());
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

    let old_tasks: Vec<Option<Task>> = active.drain(..).map(Some).collect();
    let mut old_slots: Vec<Option<Task>> = old_tasks;
    let mut rebuilt: Vec<Task> = Vec::with_capacity(n);
    for &old_idx in &new_order {
        if let Some(task) = old_slots[old_idx].take() {
            rebuilt.push(task);
        }
    }
    active = rebuilt;

    if new_order[0] != 0 {
        if let Some(&old_head_new_pos) = new_index.get(&0) {
            active[old_head_new_pos].end_current_stint(now);
        }
        active[0].mark_current(now);
    }

    save(&active);
    (active, new_index)
}

pub fn reorder_group(
    from_indices: &HashSet<usize>,
    anchor_idx: usize,
    target_idx: usize,
) -> (Vec<Task>, HashMap<usize, usize>) {
    reorder_group_at(from_indices, anchor_idx, target_idx, now_local())
}

pub fn update_text_at(idx: usize, text: &str, _now: Timestamp) -> Vec<Task> {
    let new_text = text.trim();
    if new_text.is_empty() {
        return load();
    }
    let mut active = load();
    if idx >= active.len() {
        return active;
    }
    active[idx].text = new_text.to_string();
    save(&active);
    active
}

pub fn update_text(idx: usize, text: &str) -> Vec<Task> {
    update_text_at(idx, text, now_local())
}

pub fn update_description(idx: usize, description: &str) -> Vec<Task> {
    let mut active = load();
    if idx >= active.len() {
        return active;
    }
    active[idx].description = description.to_string();
    save(&active);
    active
}

pub fn remove_at(idx: usize, now: Timestamp) -> Vec<Task> {
    let mut active = load();
    if idx >= active.len() {
        return active;
    }
    let mut removed = active.remove(idx);
    if idx == 0 {
        removed.end_current_stint(now);
    }
    removed.deleted_at = Some(now);
    let mut history = load_history_from(&history_file());
    history.push(removed);
    save_history_to(&history_file(), &history_tmp(), &history);
    if idx == 0 {
        if let Some(first) = active.first_mut() {
            first.mark_current(now);
        }
    }
    commit(active, now)
}

pub fn remove(idx: usize) -> Vec<Task> {
    remove_at(idx, now_local())
}

pub fn remove_many_at(indices: &HashSet<usize>, now: Timestamp) -> Vec<Task> {
    let mut active = load();
    let mut valid: Vec<usize> = indices
        .iter()
        .copied()
        .filter(|&i| i < active.len())
        .collect();
    if valid.is_empty() {
        return active;
    }
    valid.sort_unstable_by(|a, b| b.cmp(a));
    let had_current_removed = indices.contains(&0);
    let mut removed_tasks = Vec::new();
    for idx in valid {
        let mut task = active.remove(idx);
        if idx == 0 {
            task.end_current_stint(now);
        }
        task.deleted_at = Some(now);
        removed_tasks.push(task);
    }
    let mut history = load_history_from(&history_file());
    history.extend(removed_tasks);
    save_history_to(&history_file(), &history_tmp(), &history);
    if had_current_removed {
        if let Some(first) = active.first_mut() {
            first.mark_current(now);
        }
    }
    commit(active, now)
}

pub fn remove_many(indices: &HashSet<usize>) -> Vec<Task> {
    remove_many_at(indices, now_local())
}

pub fn format_timestamp(dt: Option<Timestamp>, now: Option<Timestamp>) -> String {
    let Some(dt) = dt else {
        return "—".to_string();
    };
    let now = now.unwrap_or_else(now_local);
    let local_dt = dt.with_timezone(&Local);
    let local_now = now.with_timezone(&Local);
    if local_dt.year() != local_now.year() {
        local_dt.format("%Y-%m-%d %H:%M").to_string()
    } else if local_dt.month() != local_now.month() {
        local_dt.format("%m-%d %H:%M").to_string()
    } else if local_dt.day() != local_now.day() {
        local_dt.format("%d %H:%M").to_string()
    } else if local_dt.hour() != local_now.hour() {
        local_dt.format("%H:%M").to_string()
    } else {
        local_dt.format("%M").to_string()
    }
}

pub fn format_duration(seconds: Option<f64>) -> String {
    let Some(seconds) = seconds else {
        return "—".to_string();
    };
    let mut total = seconds.trunc() as i64;
    if seconds < 0.0 {
        total = 0;
    }
    if total < 0 {
        total = 0;
    }
    let (minutes, sec) = (total / 60, total % 60);
    let (hours, minutes) = (minutes / 60, minutes % 60);
    let (days, hours) = (hours / 24, hours % 24);
    let (weeks, days) = (days / 7, days % 7);
    if weeks > 0 {
        format!("{weeks}w {days}d")
    } else if days > 0 {
        format!("{days}d {hours:02}h")
    } else if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else {
        format!("{minutes}m {sec:02}s")
    }
}

