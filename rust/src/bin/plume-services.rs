//! Plume session supervisor owning Wayfire and desktop daemons (replaces `plume-services`).

use plume::{
    json::{self, Value},
    runtime::{
        preferences, receive_message, request, runtime_dir, send_message, stop_gammastep,
        wayfire_socket,
    },
};
use std::{
    collections::HashMap,
    env,
    ffi::c_int,
    fs,
    os::{
        fd::AsRawFd,
        unix::{
            fs::PermissionsExt,
            net::{UnixDatagram, UnixStream},
            process::ExitStatusExt,
        },
    },
    path::Path,
    process::{Child, Command, ExitCode},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const DISPLAY_ENV: &[&str] = &["WAYLAND_DISPLAY", "WAYFIRE_SOCKET", "DISPLAY", "XAUTHORITY"];
const SIGHUP: c_int = 1;
const SIGINT: c_int = 2;
const SIGKILL: c_int = 9;
const SIGUSR1: c_int = 10;
const SIGUSR2: c_int = 12;
const SIGTERM: c_int = 15;
const POLLIN: i16 = 0x0001;

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn kill(pid: c_int, sig: c_int) -> c_int;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: c_int) -> c_int;
    fn signal(signum: c_int, handler: extern "C" fn(c_int)) -> usize;
}

extern "C" fn handle_stop(_sig: c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

fn log(message: &str) {
    eprintln!("plume: {message}");
}

fn which_exists(program: &str) -> bool {
    let p = Path::new(program);
    if p.components().count() > 1 {
        return fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    }
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(program);
        if fs::metadata(&cand).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0) {
            return true;
        }
    }
    false
}

pub fn idle_command() -> Option<Vec<String>> {
    if env::var_os("PLUME_NESTED").as_deref() == Some("1".as_ref()) {
        return None;
    }
    let privacy = preferences("privacy.ini");
    let mut argv = vec![
        "swayidle".to_owned(),
        "-w".to_owned(),
        "lock".to_owned(),
        "plume-lock".to_owned(),
    ];
    if privacy.get("lock_on_suspend").map(String::as_str) != Some("false") {
        argv.extend(["before-sleep".to_owned(), "plume-lock".to_owned()]);
    }
    if privacy.get("auto_lock").map(String::as_str) == Some("true") {
        let delay = privacy
            .get("lock_delay")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(300)
            .clamp(30, 86400);
        argv.extend([
            "timeout".to_owned(),
            delay.to_string(),
            "plume-lock".to_owned(),
        ]);
    }
    Some(argv)
}

struct Component {
    argv: Vec<String>,
    process: Option<Child>,
    failures: u32,
    started: Instant,
    retry: Instant,
}

impl Component {
    fn new(argv: Vec<String>) -> Self {
        let now = Instant::now();
        Self {
            argv,
            process: None,
            failures: 0,
            started: now,
            retry: now,
        }
    }

    fn start(&mut self) {
        let now = Instant::now();
        self.started = now;
        match Command::new(&self.argv[0]).args(&self.argv[1..]).spawn() {
            Ok(child) => self.process = Some(child),
            Err(err) => {
                log(&format!("{}: {err}", self.argv[0]));
                self.retry = now + Duration::from_secs(60);
            }
        }
    }

    fn check(&mut self, now: Instant) {
        if let Some(child) = self.process.as_mut() {
            let exited = match child.try_wait() {
                Ok(Some(status)) => Some(
                    status
                        .code()
                        .or_else(|| status.signal().map(|s| -s))
                        .unwrap_or(1),
                ),
                Ok(None) => None,
                Err(_) => Some(1),
            };
            if let Some(code) = exited {
                self.failures =
                    if now.saturating_duration_since(self.started) > Duration::from_secs(30) {
                        0
                    } else {
                        (self.failures + 1).min(6)
                    };
                let wait_secs = 1u64 << self.failures;
                self.retry = now + Duration::from_secs(wait_secs);
                log(&format!(
                    "{} завершился ({code}), повтор через {wait_secs} с",
                    self.argv[0]
                ));
                self.process = None;
            }
        }
        if self.process.is_none() && now >= self.retry {
            self.start();
        }
    }

    fn notify(&mut self, sig: c_int) {
        if let Some(child) = self.process.as_mut()
            && matches!(child.try_wait(), Ok(None))
        {
            unsafe { kill(child.id() as c_int, sig) };
        }
    }
}

fn stop_all(mut processes: Vec<Child>) {
    let mut alive = Vec::new();
    for mut p in processes.drain(..) {
        if matches!(p.try_wait(), Ok(None)) {
            unsafe { kill(p.id() as c_int, SIGTERM) };
            alive.push(p);
        }
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    for mut p in alive {
        loop {
            match p.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) if Instant::now() >= deadline => {
                    unsafe { kill(p.id() as c_int, SIGKILL) };
                    let _ = p.wait();
                    break;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            }
        }
    }
}

fn stop_async(mut proc: Child, threads: &mut Vec<std::thread::JoinHandle<()>>) {
    if !matches!(proc.try_wait(), Ok(None)) {
        return;
    }
    unsafe { kill(proc.id() as c_int, SIGTERM) };
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(proc)));
    let worker_slot = slot.clone();
    match std::thread::Builder::new().spawn(move || {
        let Some(mut proc) = worker_slot.lock().ok().and_then(|mut g| g.take()) else {
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match proc.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) if Instant::now() >= deadline => {
                    unsafe { kill(proc.id() as c_int, SIGKILL) };
                    let _ = proc.wait();
                    break;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }) {
        Ok(handle) => {
            threads.retain(|h| !h.is_finished());
            threads.push(handle);
        }
        Err(_) => {
            if let Some(proc) = slot.lock().ok().and_then(|mut g| g.take()) {
                stop_all(vec![proc]);
            }
        }
    }
}

struct Session {
    components: HashMap<String, Component>,
    color_proc: Option<Child>,
    tasks: Vec<Child>,
    stop_threads: Vec<std::thread::JoinHandle<()>>,
    started: bool,
    stopping: bool,
    events: Option<UnixStream>,
    retry_watch: Instant,
    refresh_at: Option<Instant>,
    panel_at: Option<Instant>,
}

impl Session {
    fn new() -> Self {
        Self {
            components: HashMap::new(),
            color_proc: None,
            tasks: Vec::new(),
            stop_threads: Vec::new(),
            started: false,
            stopping: false,
            events: None,
            retry_watch: Instant::now(),
            refresh_at: None,
            panel_at: None,
        }
    }

    fn apply_color(&mut self) {
        stop_gammastep();
        if let Some(mut proc) = self.color_proc.take()
            && matches!(proc.try_wait(), Ok(None))
        {
            stop_all(vec![proc]);
        }
        let color = preferences("color.ini");
        if color.get("warm").map(String::as_str) != Some("true") {
            return;
        }
        let Some(temp) = color
            .get("temperature")
            .filter(|t| {
                !t.is_empty()
                    && t.bytes().all(|b| b.is_ascii_digit())
                    && t.parse::<u32>().is_ok_and(|v| (2500..=6500).contains(&v))
            })
        else {
            return;
        };
        if !which_exists("gammastep") {
            return;
        }
        match Command::new("gammastep")
            .args(["-P", "-O", temp])
            .spawn()
        {
            Ok(child) => self.color_proc = Some(child),
            Err(err) => log(&format!("gammastep: {err}")),
        }
    }

    fn replace(&mut self, name: &str, argv: Option<Vec<String>>) {
        if let Some(prev) = self.components.remove(name)
            && let Some(proc) = prev.process
        {
            stop_async(proc, &mut self.stop_threads);
        }
        if let Some(argv) = argv {
            let mut comp = Component::new(argv);
            comp.start();
            self.components.insert(name.to_owned(), comp);
        }
    }

    fn clipboard(&mut self) {
        let enabled = preferences("privacy.ini")
            .get("clipboard_history")
            .map(String::as_str)
            .unwrap_or("true")
            == "true";
        for (mime, option) in [("text", "--store"), ("image/png", "--store-image")] {
            let cmd = enabled.then(|| {
                vec![
                    "wl-paste".to_owned(),
                    "--no-newline".to_owned(),
                    "--type".to_owned(),
                    mime.to_owned(),
                    "--watch".to_owned(),
                    "plume-clip".to_owned(),
                    option.to_owned(),
                ]
            });
            self.replace(mime, cmd);
        }
    }

    fn once(&mut self, argv: &[&str]) {
        if argv.is_empty() || !which_exists(argv[0]) {
            return;
        }
        match Command::new(argv[0]).args(&argv[1..]).spawn() {
            Ok(child) => self.tasks.push(child),
            Err(err) => log(&err.to_string()),
        }
    }

    fn start_desktop(&mut self, env_val: &Value) {
        if self.started {
            return;
        }
        let Some(entries) = env_val.as_object() else {
            return;
        };
        let mut display: Vec<(&str, &str)> = Vec::new();
        for (k, v) in entries {
            if !DISPLAY_ENV.contains(&k.as_str()) {
                continue;
            }
            let Some(s) = v.as_str() else {
                return;
            };
            if s.contains('\0') {
                return;
            }
            display.push((k.as_str(), s));
        }
        if !display
            .iter()
            .any(|(k, v)| *k == "WAYLAND_DISPLAY" && !v.is_empty())
        {
            return;
        }
        if env::var("PLUME_NESTED").as_deref() == Ok("1") {
            for key in ["DISPLAY", "XAUTHORITY"] {
                if !display.iter().any(|(k, _)| *k == key) {
                    // SAFETY: single-threaded supervisor process.
                    unsafe { env::remove_var(key) };
                }
            }
        }
        for (k, v) in display {
            // SAFETY: single-threaded supervisor process.
            unsafe { env::set_var(k, v) };
        }
        self.started = true;
        unsafe { env::set_var("GDK_BACKEND", "wayland") };

        let Ok(rt) = runtime_dir() else {
            return;
        };
        self.replace("desktop", Some(vec!["plume-desktop".to_owned()]));
        let _ = Command::new("plume-apply-theme")
            .args(["--panel", "--no-reload"])
            .status();
        self.replace("panel", Some(vec!["plume-panel".to_owned()]));
        self.replace(
            "mako",
            Some(vec![
                "mako".to_owned(),
                "-c".to_owned(),
                rt.join("mako/config").to_string_lossy().into_owned(),
            ]),
        );
        self.replace("idle", idle_command());
        self.replace(
            "launcher",
            Some(vec!["plume-launcher".to_owned(), "--daemon".to_owned()]),
        );
        self.replace(
            "power",
            Some(vec!["plume-power".to_owned(), "--daemon".to_owned()]),
        );
        self.replace("dock", Some(vec!["plume-dock".to_owned()]));
        self.clipboard();

        if env::var_os("PLUME_NESTED").as_deref() != Some("1".as_ref()) {
            for dir in ["/usr/lib/polkit-gnome", "/usr/libexec/polkit-gnome"] {
                let agent = format!("{dir}/polkit-gnome-authentication-agent-1");
                if which_exists(&agent) {
                    self.replace("polkit", Some(vec![agent]));
                    break;
                }
            }
            self.once(&["plume-displays", "restore", "--wait"]);
            self.once(&["plume-autostart"]);
            if preferences("privacy.ini")
                .get("microphone_blocked")
                .map(String::as_str)
                == Some("true")
            {
                self.once(&["wpctl", "set-mute", "@DEFAULT_AUDIO_SOURCE@", "1"]);
            }
            self.apply_color();
        }
    }

    fn watch_workspaces(&mut self) {
        // Native `plume-panel` subscribes to Wayfire workspace/focus events and
        // GDK monitor hotplug directly; only watch `output-layout-changed` here
        // if a legacy waybar runtime config is active.
        let legacy_waybar = runtime_dir()
            .ok()
            .is_some_and(|rt| rt.join("waybar/config.jsonc").is_file());
        if !legacy_waybar {
            self.retry_watch = Instant::now() + Duration::from_secs(3600);
            return;
        }
        match wayfire_socket() {
            Ok(mut stream) => {
                let data = Value::obj(vec![(
                    "events",
                    Value::Array(vec![
                        Value::Str("wset-workspace-changed".into()),
                        Value::Str("output-gain-focus".into()),
                        Value::Str("output-wset-changed".into()),
                        Value::Str("output-layout-changed".into()),
                    ]),
                )]);
                if send_message(&mut stream, "window-rules/events/watch", data).is_ok() {
                    self.events = Some(stream);
                } else {
                    self.disconnect();
                }
            }
            Err(_) => self.disconnect(),
        }
    }

    fn disconnect(&mut self) {
        self.events = None;
        self.retry_watch = Instant::now() + Duration::from_secs(10);
    }

    fn handle_workspace_event(&mut self) {
        let Some(stream) = self.events.as_mut() else {
            return;
        };
        match receive_message(stream) {
            Ok(event) => {
                if event.get("error").is_some() {
                    self.disconnect();
                } else if let Some(ev) = event.get("event").and_then(Value::as_str) {
                    self.refresh_at = Some(Instant::now() + Duration::from_millis(50));
                    if ev == "output-layout-changed" {
                        self.panel_at = Some(Instant::now() + Duration::from_millis(150));
                    }
                }
            }
            Err(_) => self.disconnect(),
        }
    }

    fn handle_wire(&mut self, bytes: &[u8]) {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return;
        };
        let Ok(msg) = json::parse(text) else {
            return;
        };
        if !msg.is_object() {
            return;
        }
        let Some(action) = msg.get("action").and_then(Value::as_str) else {
            return;
        };
        match action {
            "ready" => {
                let env_val = msg
                    .get("environment")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Vec::new()));
                self.start_desktop(&env_val);
            }
            "logout" => self.stopping = true,
            _ if self.started => match action {
                "panel" | "theme" => {
                    if let Some(c) = self.components.get_mut("panel") {
                        c.notify(SIGUSR2);
                    }
                }
                "idle" => self.replace("idle", idle_command()),
                "clipboard" => self.clipboard(),
                "color" => self.apply_color(),
                "keyboard" => {
                    if let Some(c) = self.components.get_mut("panel") {
                        c.notify(SIGUSR1);
                    }
                }
                "workspace" => {
                    self.refresh_at = Some(Instant::now() + Duration::from_millis(50));
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn run(mut self) -> ExitCode {
        let Ok(rt) = runtime_dir() else {
            log("Команда доступна внутри сессии Plume");
            return ExitCode::from(1);
        };
        let control_path = rt.join("control");
        let _ = fs::remove_file(&control_path);
        let control = match UnixDatagram::bind(&control_path) {
            Ok(sock) => sock,
            Err(err) => {
                log(&format!("control: {err}"));
                return ExitCode::from(1);
            }
        };
        struct RemoveOnDrop(std::path::PathBuf);
        impl Drop for RemoveOnDrop {
            fn drop(&mut self) {
                let _ = fs::remove_file(&self.0);
            }
        }
        let _control_guard = RemoveOnDrop(control_path.clone());
        unsafe {
            signal(SIGTERM, handle_stop);
            signal(SIGINT, handle_stop);
            signal(SIGHUP, handle_stop);
        }

        let mut wm = match Command::new("wayfire")
            .args(["-c", &rt.join("wayfire/wayfire.ini").to_string_lossy()])
            .spawn()
        {
            Ok(child) => child,
            Err(err) => {
                log(&format!("wayfire: {err}"));
                return ExitCode::from(1);
            }
        };
        let _ = fs::write(rt.join("wm.pid"), format!("{}\n", wm.id()));

        let mut buf = [0u8; 16384];
        let mut wm_status = None;

        while !self.stopping && !STOP_REQUESTED.load(Ordering::SeqCst) {
            if let Ok(Some(status)) = wm.try_wait() {
                wm_status = Some(status);
                break;
            }
            let now = Instant::now();
            self.tasks
                .retain_mut(|t| t.try_wait().ok().flatten().is_none());
            if let Some(proc) = self.color_proc.as_mut()
                && proc.try_wait().ok().flatten().is_some()
            {
                self.color_proc = None;
            }
            for comp in self.components.values_mut() {
                comp.check(now);
            }
            if self.started && self.events.is_none() && now >= self.retry_watch {
                self.watch_workspaces();
            }

            let mut timeout = Duration::from_millis(500);
            if let Some(at) = self.refresh_at {
                if now >= at {
                    if let Some(c) = self.components.get_mut("panel") {
                        c.notify(SIGUSR1);
                    }
                    self.refresh_at = None;
                } else {
                    timeout = timeout.min(at.saturating_duration_since(now));
                }
            }
            if let Some(at) = self.panel_at {
                if now >= at {
                    self.once(&["plume-apply-theme", "--panel"]);
                    self.panel_at = None;
                } else {
                    timeout = timeout.min(at.saturating_duration_since(now));
                }
            }

            let mut pfds = vec![PollFd {
                fd: control.as_raw_fd(),
                events: POLLIN,
                revents: 0,
            }];
            if let Some(ref ev) = self.events {
                pfds.push(PollFd {
                    fd: ev.as_raw_fd(),
                    events: POLLIN,
                    revents: 0,
                });
            }
            let ms = timeout.as_millis().min(c_int::MAX as u128) as c_int;
            let rc = unsafe { poll(pfds.as_mut_ptr(), pfds.len(), ms) };
            if rc > 0 {
                if pfds[0].revents & POLLIN != 0
                    && let Ok(n) = control.recv(&mut buf)
                {
                    self.handle_wire(&buf[..n]);
                }
                if pfds.len() > 1 && pfds[1].revents != 0 {
                    self.handle_workspace_event();
                }
            }
        }

        self.disconnect();
        let mut children: Vec<Child> = self
            .components
            .into_values()
            .filter_map(|c| c.process)
            .collect();
        if let Some(proc) = self.color_proc.take() {
            children.push(proc);
        }
        children.append(&mut self.tasks);
        stop_all(children);
        stop_all(vec![wm]);
        for handle in self.stop_threads.drain(..) {
            let _ = handle.join();
        }

        if self.stopping || STOP_REQUESTED.load(Ordering::SeqCst) {
            return ExitCode::SUCCESS;
        }
        if let Some(status) = wm_status {
            if status.signal() == Some(SIGTERM) {
                return ExitCode::SUCCESS;
            }
            if let Some(code) = status.code() {
                return ExitCode::from(code as u8);
            }
            if let Some(sig) = status.signal() {
                return ExitCode::from((128 + sig) as u8);
            }
        }
        ExitCode::SUCCESS
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.len() != 1 {
        return ExitCode::from(2);
    }
    let action = args[0].as_str();
    if action == "run" {
        return Session::new().run();
    }
    let sent = if action == "ready" {
        let mut env_entries = Vec::new();
        for &k in DISPLAY_ENV {
            if let Ok(v) = env::var(k) {
                env_entries.push((k.to_owned(), Value::Str(v)));
            }
        }
        request(action, vec![("environment", Value::Object(env_entries))])
    } else if matches!(
        action,
        "logout" | "workspace" | "keyboard" | "idle" | "clipboard" | "color"
    ) {
        request(action, Vec::new())
    } else {
        return ExitCode::from(2);
    };

    if !sent {
        log("Нет связи с диспетчером сессии");
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_control_messages_do_not_crash_or_start_session() {
        let mut session = Session::new();
        for wire in [
            br#"{"action":"ready","environment":null}"#.as_slice(),
            br#"{"action":"ready","environment":[]}"#,
            br#"{"action":"ready","environment":{"WAYLAND_DISPLAY":1}}"#,
            br#"{"action":"ready","environment":{"WAYLAND_DISPLAY":"bad\u0000path"}}"#,
            br#"{"action":"ready","environment":{"WAYLAND_DISPLAY":"bad\ud800"}}"#,
            br#"{"action":"ready","environment":{"WAYLAND_DISPLAY":"test","DISPLAY":{}}}"#,
            b"{",
            b"null",
            b"{}",
        ] {
            session.handle_wire(wire);
            assert!(!session.started);
            assert!(!session.stopping);
        }
        let deep = "[".repeat(2000);
        session.handle_wire(deep.as_bytes());
        assert!(!session.stopping);
        session.handle_wire(br#"{"action":"logout"}"#);
        assert!(session.stopping);
    }
}
