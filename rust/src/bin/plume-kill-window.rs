//! Forcefully terminate the process owning the currently focused Wayfire toplevel window.

use plume::{json::Value, runtime::call};
use rustix::process::{self, Pid, PidfdFlags, Signal};
use std::{
    ffi::c_int,
    fs,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    process::ExitCode,
};

const PROTECTED_COMMS: &[&str] = &[
    "wayfire",
    "plume-session",
    "plume-services",
    "plume-desktop",
    "plume-dock",
    "plume-panel",
    "waybar",
    "mako",
    "Xwayland",
    "systemd",
    "dbus-broker",
    "dbus-daemon",
];

const POLLIN: i16 = 0x0001;

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn poll(fds: *mut PollFd, nfds: usize, timeout: c_int) -> c_int;
}

fn target_pid_from_view(reply: &Value) -> Option<i32> {
    let info = reply.get("info")?;
    if info.get("type").and_then(Value::as_str) != Some("toplevel") {
        return None;
    }
    let pid = info.get("pid").and_then(Value::as_i64)?;
    if pid <= 1 || pid > i32::MAX as i64 {
        return None;
    }
    Some(pid as i32)
}

fn is_protected_comm(comm: &str) -> bool {
    PROTECTED_COMMS.contains(&comm.trim())
}

fn terminate_pid(raw_pid: i32, grace_ms: c_int) -> Result<(), String> {
    let own_pid = process::getpid().as_raw_pid();
    if raw_pid <= 1 || raw_pid == own_pid {
        return Err("Недопустимый PID".to_owned());
    }
    let proc_dir = format!("/proc/{raw_pid}");
    let meta = fs::metadata(&proc_dir).map_err(|e| e.to_string())?;
    if meta.uid() != process::getuid().as_raw() {
        return Err("Процесс принадлежит другому пользователю".to_owned());
    }
    let comm = fs::read_to_string(format!("{proc_dir}/comm")).map_err(|e| e.to_string())?;
    if is_protected_comm(&comm) {
        return Err("Нельзя завершить системный процесс сессии".to_owned());
    }

    let pid = Pid::from_raw(raw_pid).ok_or_else(|| "Некорректный PID".to_owned())?;
    let fd = process::pidfd_open(pid, PidfdFlags::empty()).map_err(|e| e.to_string())?;

    // Re-check uid and comm after acquiring pidfd to close the race window with exit/PID reuse/exec.
    let meta_after = fs::metadata(&proc_dir).map_err(|e| e.to_string())?;
    if meta_after.uid() != process::getuid().as_raw() {
        return Err("Процесс принадлежит другому пользователю".to_owned());
    }
    let comm_after = fs::read_to_string(format!("{proc_dir}/comm")).map_err(|e| e.to_string())?;
    if is_protected_comm(&comm_after) || comm_after.trim() != comm.trim() {
        return Err("Нельзя завершить системный процесс сессии".to_owned());
    }

    process::pidfd_send_signal(&fd, Signal::TERM).map_err(|e| e.to_string())?;

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(grace_ms.max(0) as u64);
    let mut pfd = PollFd {
        fd: fd.as_raw_fd(),
        events: POLLIN,
        revents: 0,
    };
    loop {
        let now = std::time::Instant::now();
        if now >= deadline {
            let _ = process::pidfd_send_signal(&fd, Signal::KILL);
            break;
        }
        let rem = deadline.saturating_duration_since(now);
        let timeout_ms = rem.as_millis().clamp(1, c_int::MAX as u128) as c_int;
        let rc = unsafe { poll(&mut pfd, 1, timeout_ms) };
        if rc > 0 {
            break;
        }
        if rc == 0 {
            let _ = process::pidfd_send_signal(&fd, Signal::KILL);
            break;
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            let _ = process::pidfd_send_signal(&fd, Signal::KILL);
            break;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let Ok(reply) = call("window-rules/get-focused-view", None) else {
        return ExitCode::from(1);
    };
    if reply
        .get("error")
        .is_some_and(|e| !matches!(e, Value::Null | Value::Bool(false)))
    {
        return ExitCode::from(1);
    }
    let Some(pid) = target_pid_from_view(&reply) else {
        return ExitCode::SUCCESS;
    };
    match terminate_pid(pid, 500) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("plume-kill-window: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plume::json;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    #[test]
    fn validates_view_type_and_protected_processes() {
        let top = json::parse(r#"{"info":{"type":"toplevel","pid":1234}}"#).unwrap();
        assert_eq!(target_pid_from_view(&top), Some(1234));

        let panel = json::parse(r#"{"info":{"type":"panel","pid":1234}}"#).unwrap();
        assert_eq!(target_pid_from_view(&panel), None);

        let bg = json::parse(r#"{"info":{"type":"background","pid":1234}}"#).unwrap();
        assert_eq!(target_pid_from_view(&bg), None);

        let bad_pid = json::parse(r#"{"info":{"type":"toplevel","pid":-1}}"#).unwrap();
        assert_eq!(target_pid_from_view(&bad_pid), None);

        assert!(is_protected_comm("wayfire\n"));
        assert!(is_protected_comm("Xwayland"));
        assert!(!is_protected_comm("waterfox-bin"));
    }

    #[test]
    fn kills_normal_and_sigterm_ignoring_child() {
        let mut normal = Command::new("sleep").arg("10").spawn().unwrap();
        terminate_pid(normal.id() as i32, 500).unwrap();
        assert_eq!(normal.wait().unwrap().signal(), Some(Signal::TERM.as_raw()));

        let mut stubborn = Command::new("sh")
            .args(["-c", "trap '' TERM; sleep 10"])
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(50));
        terminate_pid(stubborn.id() as i32, 150).unwrap();
        assert_eq!(stubborn.wait().unwrap().signal(), Some(Signal::KILL.as_raw()));
    }
}
