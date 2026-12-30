//! macOS permission helpers (Accessibility / Input Monitoring) for the global
//! hotkey. On non-macOS platforms every check reports healthy.

use std::process::Command;

const ACCESSIBILITY_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
const INPUT_MONITORING_URL: &str =
    "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent";

pub fn is_accessibility_trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "ApplicationServices", kind = "framework")]
        extern "C" {
            fn AXIsProcessTrusted() -> bool;
        }
        // SAFETY: AXIsProcessTrusted has no preconditions.
        return unsafe { AXIsProcessTrusted() };
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

pub fn prompt_for_accessibility() -> bool {
    #[cfg(target_os = "macos")]
    {
        // Without linking ApplicationServices' dictionary API, fall back to the
        // trust check and direct the user to System Settings if denied.
        is_accessibility_trusted()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

fn open_url(url: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(url).status();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = url;
    }
}

pub fn open_accessibility_settings() {
    open_url(ACCESSIBILITY_URL);
}

pub fn open_input_monitoring_settings() {
    open_url(INPUT_MONITORING_URL);
}

pub fn is_input_monitoring_trusted() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGPreflightListenEventAccess() -> bool;
        }
        // SAFETY: no preconditions.
        return unsafe { CGPreflightListenEventAccess() };
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

pub fn request_input_monitoring() -> bool {
    #[cfg(target_os = "macos")]
    {
        #[link(name = "CoreGraphics", kind = "framework")]
        extern "C" {
            fn CGRequestListenEventAccess() -> bool;
        }
        // SAFETY: no preconditions.
        let granted = unsafe { CGRequestListenEventAccess() };
        if granted {
            return true;
        }
        return is_input_monitoring_trusted();
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

pub fn secure_input_pid() -> Option<i32> {
    #[cfg(target_os = "macos")]
    {
        let output = Command::new("ioreg")
            .args(["-l", "-w", "0"])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout);
        let marker = "\"kCGSSessionSecureInputPID\"=";
        for line in text.lines() {
            if let Some(idx) = line.find(marker) {
                let rest = line[idx + marker.len()..].trim_start();
                let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(pid) = digits.parse::<i32>() {
                    if pid > 0 {
                        return Some(pid);
                    }
                }
            }
        }
        None
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

pub fn secure_input_holder() -> Option<(i32, String)> {
    let pid = secure_input_pid()?;
    let command = Command::new("ps")
        .args(["-o", "comm=", "-p", &pid.to_string()])
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "<unknown>".to_string());
    Some((pid, command))
}

pub fn diagnose_hotkey_environment() -> Vec<String> {
    #[allow(unused_mut)]
    let mut warnings = Vec::new();
    #[cfg(target_os = "macos")]
    {
        if !is_accessibility_trusted() {
            let exe = std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "<unknown>".to_string());
            warnings.push(format!(
                "Accessibility access is not granted for this binary ({exe}); the hotkey listener cannot install its event tap. Enable it in System Settings \u{2192} Privacy & Security \u{2192} Accessibility."
            ));
        }
        if !is_input_monitoring_trusted() {
            let exe = std::env::current_exe()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| "<unknown>".to_string());
            warnings.push(format!(
                "Input Monitoring is not granted for this binary ({exe}); the event tap will only see modifier keys, so the hotkey will never fire. Enable it in System Settings \u{2192} Privacy & Security \u{2192} Input Monitoring."
            ));
        }
        if let Some((pid, comm)) = secure_input_holder() {
            warnings.push(format!(
                "Secure Input is currently enabled by PID {pid} ({comm}); macOS is suppressing keystrokes for all event taps, so the hotkey will not fire until that process releases it. This is most often caused by a pending system auth dialog hidden behind another window or on another Space."
            ));
        }
    }
    warnings
}

pub fn ensure_hotkey_permissions() -> bool {
    #[cfg(target_os = "macos")]
    {
        let input_ok = request_input_monitoring();
        let access_ok = prompt_for_accessibility();
        if !access_ok {
            open_accessibility_settings();
        } else if !input_ok {
            open_input_monitoring_settings();
        }
        access_ok && input_ok && secure_input_pid().is_none()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}
