use std::collections::HashSet;
use std::fs;
use std::sync::Mutex;

use task_stack::hotkey::{parse, Modifier, NamedKey};
use task_stack::icon::{color_for, fg_for, make_icon};
use task_stack::settings::{
    self, IconThreshold, Settings, WindowGeometry, DEFAULT_FONT_FAMILY, DEFAULT_FONT_SIZE,
    DEFAULT_HOTKEY, DEFAULT_THRESHOLDS,
};
use task_stack::stack::{self, Event, Task, Timestamp};

static HOME_LOCK: Mutex<()> = Mutex::new(());

fn ts(s: &str) -> Timestamp {
    stack::parse_timestamp_str(s).unwrap()
}

fn with_temp_home<T>(f: impl FnOnce(&std::path::Path) -> T) -> T {
    let _guard = HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let old_home = std::env::var_os("HOME");
    std::env::set_var("HOME", dir.path());
    let result = f(dir.path());
    match old_home {
        Some(home) => std::env::set_var("HOME", home),
        None => std::env::remove_var("HOME"),
    }
    result
}

#[test]
fn task_duration_and_events() {
    let start = ts("2026-05-01T15:00:00+00:00");
    let end = ts("2026-05-01T15:30:00+00:00");
    let later = ts("2026-05-01T16:00:00+00:00");
    let mut task = Task::new("Write README", Some(start));
    assert_eq!(task.started_at(), None);
    assert_eq!(task.last_current(), None);
    task.mark_current(start);
    assert_eq!(task.started_at(), Some(start));
    assert_eq!(task.last_current(), Some(start));
    assert_eq!(task.live_duration(end), 1800.0);
    task.end_current_stint(end);
    assert_eq!(task.duration(), 1800.0);
    assert_eq!(task.last_current(), Some(end));
    assert_eq!(task.live_duration(later), 1800.0);
    task.mark_current(later);
    assert_eq!(task.duration(), 1800.0);
    assert_eq!(task.live_duration(ts("2026-05-01T16:01:00+00:00")), 1860.0);
}

#[test]
fn push_pop_and_soft_delete() {
    with_temp_home(|home| {
        let t0 = ts("2026-05-01T10:00:00+00:00");
        let t1 = ts("2026-05-01T10:05:00+00:00");
        let t2 = ts("2026-05-01T10:10:00+00:00");

        let tasks = stack::push_at("  First  ", t0);
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].text, "First");
        assert_eq!(tasks[0].created_at, Some(t0));
        assert_eq!(tasks[0].events.len(), 1);
        assert_eq!(tasks[0].events[0].ended_at, None);

        let tasks = stack::push_at("Second", t1);
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].text, "Second");
        assert_eq!(tasks[1].text, "First");
        // Pushing ends the previous top task's stint.
        assert_eq!(tasks[1].events.last().unwrap().ended_at, Some(t1));

        let (removed, tasks) = stack::pop_at(t2);
        let removed = removed.unwrap();
        assert_eq!(removed.text, "Second");
        assert_eq!(removed.deleted_at, Some(t2));
        assert_eq!(removed.events.last().unwrap().ended_at, Some(t2));
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].text, "First");
        assert_eq!(tasks[0].events.last().unwrap().ended_at, None);

        let history = stack::deleted();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].text, "Second");

        // Active and deleted entries live in separate YAML files.
        let active_yaml = fs::read_to_string(home.join(".task-stack.yaml")).unwrap();
        assert!(active_yaml.contains("First"));
        assert!(!active_yaml.contains("Second"));
        let history_yaml =
            fs::read_to_string(home.join(".task-stack.history.yaml")).unwrap();
        assert!(history_yaml.contains("Second"));
    });
}

#[test]
fn push_next_and_push_last() {
    with_temp_home(|_| {
        let t0 = ts("2026-05-01T10:00:00+00:00");
        let t1 = ts("2026-05-01T10:01:00+00:00");
        let t2 = ts("2026-05-01T10:02:00+00:00");
        let t3 = ts("2026-05-01T10:03:00+00:00");

        // Empty stack: both behave like push and make the task current.
        let tasks = stack::push_next_at("A", t0);
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].events.len(), 1);
        let tasks = stack::push_last_at("B", t1);
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].text, "A");
        assert_eq!(tasks[1].text, "B");
        assert_eq!(tasks[1].events.len(), 0);

        let tasks = stack::push_next_at("C", t2);
        assert_eq!(
            tasks.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            vec!["A", "C", "B"]
        );
        assert_eq!(tasks[1].events.len(), 0);
        assert_eq!(tasks[0].events.len(), 1);

        let tasks = stack::push_last_at("D", t3);
        assert_eq!(
            tasks.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            vec!["A", "C", "B", "D"]
        );
    });
}

#[test]
fn reorder_and_promote_manage_head_stints() {
    with_temp_home(|_| {
        let t0 = ts("2026-05-01T10:00:00+00:00");
        let t1 = ts("2026-05-01T10:01:00+00:00");
        let t2 = ts("2026-05-01T10:02:00+00:00");
        stack::push_at("A", t0);
        stack::push_at("B", t1);
        stack::push_at("C", t2);
        // Stack is [C, B, A], C is current.

        let t3 = ts("2026-05-01T10:03:00+00:00");
        let tasks = stack::promote_at(2, t3);
        assert_eq!(
            tasks.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            vec!["A", "C", "B"]
        );
        // Old head C ended its stint, new head A started one.
        let c = tasks.iter().find(|t| t.text == "C").unwrap();
        assert_eq!(c.events.last().unwrap().ended_at, Some(t3));
        let a = tasks.iter().find(|t| t.text == "A").unwrap();
        assert_eq!(a.events.len(), 2);
        assert_eq!(a.events.last().unwrap().ended_at, None);
        assert_eq!(a.events.last().unwrap().started_at, t3);

        // Reordering below the head does not touch head stints.
        let t4 = ts("2026-05-01T10:04:00+00:00");
        let tasks = stack::reorder_at(2, 1, t4);
        assert_eq!(
            tasks.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            vec!["A", "B", "C"]
        );
        let a = tasks.iter().find(|t| t.text == "A").unwrap();
        assert_eq!(a.events.len(), 2);
        assert_eq!(a.events.last().unwrap().ended_at, None);
        // Out-of-range or no-op reorders leave everything unchanged.
        let before = stack::load();
        let after = stack::reorder_at(9, 0, t4);
        assert_eq!(before, after);
        let after = stack::reorder_at(1, 1, t4);
        assert_eq!(before, after);
    });
}

#[test]
fn reorder_group_moves_block_and_maps_indices() {
    with_temp_home(|_| {
        let t0 = ts("2026-05-01T10:00:00+00:00");
        stack::push_at("A", t0);
        stack::push_at("B", t0);
        stack::push_at("C", t0);
        stack::push_at("D", t0);
        stack::push_at("E", t0);
        // Stack: [E, D, C, B, A]
        let group: HashSet<usize> = [0, 2].into_iter().collect(); // E and C
        let (tasks, map) = stack::reorder_group_at(
            &group,
            0,
            3,
            ts("2026-05-01T10:01:00+00:00"),
        );
        assert_eq!(
            tasks.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            vec!["D", "B", "A", "E", "C"]
        );
        assert_eq!(map.get(&0), Some(&3));
        assert_eq!(map.get(&2), Some(&4));
        assert_eq!(map.get(&1), Some(&0));
        assert_eq!(map.get(&3), Some(&1));
        assert_eq!(map.get(&4), Some(&2));
        // Old head E ended; new head D started.
        let e = tasks.iter().find(|t| t.text == "E").unwrap();
        assert!(e.events.last().unwrap().ended_at.is_some());
        let d = tasks.iter().find(|t| t.text == "D").unwrap();
        assert_eq!(d.events.len(), 2);
        assert_eq!(d.events.last().unwrap().ended_at, None);
    });
}

#[test]
fn update_remove_and_remove_many() {
    with_temp_home(|_| {
        let t0 = ts("2026-05-01T10:00:00+00:00");
        let t1 = ts("2026-05-01T10:01:00+00:00");
        for name in ["A", "B", "C", "D"] {
            stack::push_at(name, t0);
        }
        // [D, C, B, A]
        let tasks = stack::update_text(2, "  Beta  ");
        assert_eq!(tasks[2].text, "Beta");
        let before = stack::load();
        let after = stack::update_text(2, "   ");
        assert_eq!(before, after);

        let tasks = stack::update_description(1, "notes");
        assert_eq!(tasks[1].description, "notes");

        let tasks = stack::remove_at(0, t1);
        assert_eq!(
            tasks.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            vec!["C", "Beta", "A"]
        );
        assert_eq!(tasks[0].events.len(), 2);
        assert_eq!(tasks[0].events.last().unwrap().ended_at, None);

        let indices: HashSet<usize> = [0, 2].into_iter().collect();
        let tasks = stack::remove_many_at(&indices, t1);
        assert_eq!(
            tasks.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            vec!["Beta"]
        );
        assert_eq!(tasks[0].events.last().unwrap().ended_at, None);
        // No removal leaves the stack unchanged.
        let before = stack::load();
        let after = stack::remove_many_at(&HashSet::new(), t1);
        assert_eq!(before, after);
    });
}

#[test]
fn legacy_json_stack_migrates() {
    with_temp_home(|home| {
        let legacy = home.join(".task-stack.json");
        fs::write(
            &legacy,
            r#"[
  {"text": "Json active", "started_at": "2026-05-01T10:00:00+00:00", "last_current": "2026-05-01T10:05:00+00:00", "duration": 0},
  {"text": "Json deleted", "started_at": "2026-04-30T10:00:00+00:00", "last_current": "2026-04-30T11:00:00+00:00", "deleted_at": "2026-04-30T12:00:00+00:00"}
]"#,
        )
        .unwrap();
        let tasks = stack::load();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].text, "Json active");
        assert_eq!(tasks[0].events.len(), 1);
        assert_eq!(stack::deleted()[0].text, "Json deleted");
        assert!(home.join(".task-stack.yaml").exists());
        assert!(home.join(".task-stack.json.bak").exists());
        assert!(!legacy.exists());
    });
}

#[test]
fn legacy_formats_migrate() {
    with_temp_home(|home| {
        let active_yaml = "\
- text: Legacy active
  started_at: '2026-05-01T10:00:00+00:00'
  last_current: '2026-05-01T10:05:00+00:00'
- text: Legacy deleted
  started_at: '2026-04-30T10:00:00+00:00'
  last_current: '2026-04-30T11:00:00+00:00'
  deleted_at: '2026-04-30T12:00:00+00:00'
";
        fs::write(home.join(".task-stack.yaml"), active_yaml).unwrap();
        let tasks = stack::load();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].text, "Legacy active");
        assert_eq!(tasks[0].events.len(), 1);
        assert_eq!(tasks[0].events[0].started_at, ts("2026-05-01T10:00:00+00:00"));
        assert_eq!(
            tasks[0].events[0].ended_at,
            Some(ts("2026-05-01T10:05:00+00:00"))
        );
        let history = stack::deleted();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].text, "Legacy deleted");
        // Inline deleted tasks moved out of the active file.
        let active_yaml = fs::read_to_string(home.join(".task-stack.yaml")).unwrap();
        assert!(!active_yaml.contains("Legacy deleted"));
    });
}

#[test]
fn yaml_event_round_trip() {
    with_temp_home(|_| {
        let t0 = ts("2026-05-01T10:00:00+00:00");
        let t1 = ts("2026-05-01T10:05:00+00:00");
        let mut task = Task::new("Unicode ✓", Some(t0));
        task.description = "Line 1\nLine 2".to_string();
        task.events = vec![Event::new(t0, Some(t1)), Event::new(t1, None)];
        stack::save(&[task.clone()]);
        let loaded = stack::load();
        assert_eq!(loaded, vec![task]);
    });
}

#[test]
fn timestamp_and_duration_formatting() {
    let now = ts("2026-05-01T15:30:00+00:00");
    assert_eq!(stack::format_timestamp(None, Some(now)), "—");
    assert_eq!(
        stack::format_timestamp(Some(ts("2025-05-01T15:00:00+00:00")), Some(now)),
        "2025-05-01 15:00"
    );
    assert_eq!(
        stack::format_timestamp(Some(ts("2026-04-30T15:00:00+00:00")), Some(now)),
        "04-30 15:00"
    );
    assert_eq!(
        stack::format_timestamp(Some(ts("2026-05-01T10:00:00+00:00")), Some(now)),
        "10:00"
    );
    assert_eq!(
        stack::format_timestamp(Some(ts("2026-05-01T15:05:00+00:00")), Some(now)),
        "05"
    );

    assert_eq!(stack::format_duration(None), "—");
    assert_eq!(stack::format_duration(Some(45.0)), "0m 45s");
    assert_eq!(stack::format_duration(Some(125.0)), "2m 05s");
    assert_eq!(stack::format_duration(Some(2.0 * 3600.0 + 5.0 * 60.0)), "2h 05m");
    assert_eq!(
        stack::format_duration(Some(3.0 * 86400.0 + 4.0 * 3600.0)),
        "3d 04h"
    );
    assert_eq!(
        stack::format_duration(Some(2.0 * 7.0 * 86400.0 + 3.0 * 86400.0)),
        "2w 3d"
    );
    assert_eq!(stack::format_duration(Some(-10.0)), "0m 00s");
}

#[test]
fn settings_defaults_roundtrip_and_validation() {
    with_temp_home(|home| {
        let defaults = settings::load();
        assert_eq!(defaults.hotkey, DEFAULT_HOTKEY);
        assert_eq!(defaults.font_family, DEFAULT_FONT_FAMILY);
        assert_eq!(defaults.font_size, DEFAULT_FONT_SIZE);
        assert_eq!(defaults.backend, "local");
        assert_eq!(defaults.agentic_api_url, "http://127.0.0.1:8600");
        assert_eq!(defaults.window, None);
        assert!(defaults.icon_thresholds.is_none());

        let mut s = Settings::default();
        s.window = Some(WindowGeometry {
            width: 500,
            height: 400,
            x: -10,
            y: 20,
        });
        assert_eq!(s.window.unwrap().to_geometry_string(), "500x400-10+20");
        s.hotkey = "alt+space".to_string();
        s.font_family = "Inter".to_string();
        s.font_size = 14;
        s.backend = "agentic".to_string();
        s.agentic_api_url = "http://127.0.0.1:9000".to_string();
        s.icon_thresholds = Some(vec![
            IconThreshold {
                min_count: 5,
                color: (1, 2, 3),
            },
            IconThreshold {
                min_count: 1,
                color: (0xaa, 0xbb, 0xcc),
            },
        ]);
        settings::save(&s);
        let loaded = settings::load();
        assert_eq!(loaded, s);
        let text = fs::read_to_string(home.join(".task-stack.settings.yaml")).unwrap();
        assert!(text.contains("window:"));
        assert!(text.contains("icon_thresholds:"));
        assert!(text.contains("#aabbcc"));
        assert!(text.contains("backend: agentic"));
        assert!(text.contains("agentic_api_url: http://127.0.0.1:9000"));

        // Invalid values fall back to defaults on load.
        fs::write(
            home.join(".task-stack.settings.yaml"),
            "window: 5\nhotkey: '  '\nfont_family: ''\nfont_size: 500\nicon_thresholds:\n  - min_count: bad\n",
        )
        .unwrap();
        let loaded = settings::load();
        assert_eq!(loaded.hotkey, DEFAULT_HOTKEY);
        assert_eq!(loaded.font_family, DEFAULT_FONT_FAMILY);
        assert_eq!(loaded.font_size, DEFAULT_FONT_SIZE);
        assert_eq!(loaded.window, None);
        assert_eq!(loaded.icon_thresholds, None);

        // `agentic_url` is accepted as an alias and written as `agentic_api_url`.
        fs::write(
            home.join(".task-stack.settings.yaml"),
            "backend: agentic\nagentic_url: http://127.0.0.1:9100/\n",
        )
        .unwrap();
        let loaded = settings::load();
        assert_eq!(loaded.backend, "agentic");
        assert_eq!(loaded.agentic_api_url, "http://127.0.0.1:9100");

        // Resolved thresholds are sorted ascending and default when absent.
        let mut expected_defaults = DEFAULT_THRESHOLDS.to_vec();
        expected_defaults.reverse();
        assert_eq!(
            Settings::default().resolved_icon_thresholds(),
            expected_defaults
        );
        let mut custom = Settings::default();
        custom.icon_thresholds = s.icon_thresholds.clone();
        assert_eq!(
            custom.resolved_icon_thresholds(),
            vec![(1, (0xaa, 0xbb, 0xcc)), (5, (1, 2, 3))]
        );
    });
}

#[test]
fn legacy_settings_json_migrates() {
    with_temp_home(|home| {
        let legacy = home.join(".task-stack.settings.json");
        fs::write(
            &legacy,
            r#"{"hotkey": "alt+f1", "font_family": "Mono", "font_size": 12, "window": {"width": 320, "height": 200, "x": 1, "y": 2}}"#,
        )
        .unwrap();
        let loaded = settings::load();
        assert_eq!(loaded.hotkey, "alt+f1");
        assert_eq!(loaded.font_family, "Mono");
        assert_eq!(loaded.font_size, 12);
        assert!(home.join(".task-stack.settings.yaml").exists());
        assert!(home.join(".task-stack.settings.json.bak").exists());
        assert!(!legacy.exists());
    });
}

#[test]
fn hotkey_parser() {
    let spec = parse("Ctrl+Shift+T").unwrap();
    assert!(spec.has_modifier(Modifier::Ctrl));
    assert!(spec.has_modifier(Modifier::Shift));
    assert!(!spec.has_modifier(Modifier::Alt));
    assert_eq!(spec.pretty, "Ctrl+Shift+t");
    assert_eq!(spec.apple_vk(), Some(0x11));
    assert!(spec.matches_char('t'));
    assert!(spec.to_global_hotkey().is_some());

    let spec = parse("option+control+f24").unwrap();
    assert!(spec.has_modifier(Modifier::Alt));
    assert!(spec.has_modifier(Modifier::Ctrl));
    assert_eq!(spec.pretty, "Alt+Ctrl+F24");

    let spec = parse("super+page_up").unwrap();
    assert!(spec.has_modifier(Modifier::Cmd));
    assert!(spec.matches_named(NamedKey::PageUp));
    assert_eq!(spec.pretty, "Cmd+Page_Up");

    let spec = parse("cmd+/").unwrap();
    assert_eq!(spec.apple_vk(), Some(0x2C));

    // Punctuation and digit hotkeys also bind their numpad counterparts.
    use global_hotkey::hotkey::{Code, Modifiers};
    let spec = parse("ctrl+.").unwrap();
    let codes: Vec<Code> = spec
        .to_global_hotkeys()
        .into_iter()
        .map(|h| h.key)
        .collect();
    assert!(codes.contains(&Code::Period));
    assert!(codes.contains(&Code::NumpadDecimal));
    assert!(spec
        .to_global_hotkeys()
        .iter()
        .all(|h| h.mods.contains(Modifiers::CONTROL)));

    assert!(parse("").is_err());
    assert!(parse("ctrl+shift").is_err());
    assert!(parse("ctrl+a+b").is_err());
    assert!(parse("ctrl+f25").is_err());
    assert!(parse("t").is_err());
    assert!(parse("hyper+t").is_err());
    assert!(parse("ctrl+").is_err());
}

#[test]
fn icon_generation() {
    assert_eq!(color_for(0, &DEFAULT_THRESHOLDS), (120, 120, 120));
    assert_eq!(color_for(1, &DEFAULT_THRESHOLDS), (70, 130, 180));
    assert_eq!(color_for(6, &DEFAULT_THRESHOLDS), (220, 180, 0));
    assert_eq!(color_for(11, &DEFAULT_THRESHOLDS), (200, 50, 50));
    assert_eq!(fg_for((0, 0, 0)), (255, 255, 255));
    assert_eq!(fg_for((255, 255, 255)), (0, 0, 0));

    let icon = make_icon(0, None);
    assert_eq!((icon.width, icon.height), (64, 64));
    assert_eq!(icon.pixel(32, 32), (120, 120, 120, 255));
    assert_eq!(icon.pixel(0, 0), (0, 0, 0, 0));

    let icon = make_icon(12, None);
    assert_eq!(icon.pixel(32, 10), (200, 50, 50, 255));
}
