#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() {
    if let Err(err) = task_stack::app::run() {
        eprintln!("task-stack: {err}");
        std::process::exit(1);
    }
}
