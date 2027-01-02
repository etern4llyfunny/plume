//! Plume Wayland session launcher (replaces `plume-session` shell script).

use gtk::glib;
use std::{
    env,
    ffi::c_int,
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::atomic::{AtomicBool, Ordering},
};

const SIGHUP: c_int = 1;
const SIGINT: c_int = 2;
const SIGTERM: c_int = 15;

static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn kill(pid: c_int, sig: c_int) -> c_int;
    fn signal(signum: c_int, handler: extern "C" fn(c_int)) -> usize;
}

extern "C" fn forward_signal(_sig: c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
}

fn is_executable(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn command_exists(name: &str) -> bool {
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&path_var).any(|dir| is_executable(&dir.join(name)))
}

fn read_plume_pref(path: &Path, key: &str, fallback: &str) -> String {
    let Ok(content) = fs::read_to_string(path) else {
        return fallback.to_owned();
    };
    let mut found = None;
    for line in content.lines() {
        if let Some((k, v)) = line.split_once('=')
            && k.trim() == key
        {
            found = Some(v.trim().replace(' ', ""));
        }
    }
    found.filter(|s| !s.is_empty()).unwrap_or_else(|| fallback.to_owned())
}

fn has_cursor_theme(home: &Path, theme: &str) -> bool {
    if theme.is_empty() {
        return false;
    }
    let bases = [
        home.join(".local/share/icons"),
        home.join(".icons"),
        PathBuf::from("/usr/local/share/icons"),
        PathBuf::from("/usr/share/icons"),
    ];
    bases.iter().any(|base| base.join(theme).join("cursors").is_dir())
}

fn create_runtime_dir() -> Result<PathBuf, String> {
    let base = env::var("XDG_RUNTIME_DIR")
        .ok()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    for _ in 0..32 {
        let rand = glib::uuid_string_random();
        let suffix: String = rand
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(8)
            .collect();
        let cand = base.join(format!("plume-{suffix}"));
        if fs::DirBuilder::new().mode(0o700).create(&cand).is_ok() {
            return Ok(cand);
        }
    }
    Err("Не удалось создать временный каталог сессии".to_owned())
}

fn has_gsettings_schema(schema: &str) -> bool {
    Command::new("gsettings")
        .arg("list-schemas")
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .any(|line| line == schema)
        })
}

fn set_gsetting(schema: &str, key: &str, value: &str) {
    let _ = Command::new("gsettings")
        .args(["set", schema, key, value])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

struct RtCleanup(PathBuf);
impl Drop for RtCleanup {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn main() -> ExitCode {
    let self_exe = env::current_exe().unwrap_or_else(|_| PathBuf::from("plume-session"));
    let self_dir = self_exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));

    let root = if let Ok(r) = env::var("PLUME_ROOT")
        && !r.is_empty()
        && Path::new(&r).join("config").is_dir()
    {
        PathBuf::from(r)
    } else if self_dir.join("config/wayfire").is_dir() {
        self_dir.clone()
    } else if self_dir.join("../share/plume/config").is_dir() {
        fs::canonicalize(self_dir.join("../share/plume"))
            .unwrap_or_else(|_| self_dir.join("../share/plume"))
    } else {
        PathBuf::from("/usr/share/plume")
    };

    if !root.join("config/wayfire/wayfire.ini").is_file() {
        eprintln!(
            "plume: конфигурация Wayfire не найдена в {}",
            root.display()
        );
        return ExitCode::from(1);
    }

    let mut data_dir = root.join("share");
    let mut plugin_dir = self_dir.clone();
    if !data_dir.join("wayfire/metadata").is_dir() {
        data_dir = root
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("/usr/share"));
        plugin_dir = data_dir
            .parent()
            .unwrap_or_else(|| Path::new("/usr"))
            .join("lib/wayfire");
    } else if !plugin_dir.join("libplumedecor.so").is_file()
        && let Some(parent) = self_dir.parent()
        && parent.join("libplumedecor.so").is_file()
    {
        plugin_dir = parent.to_path_buf();
    }

    for app in [
        "plume-services",
        "plume-apply-theme",
        "plume-pinned",
        "plume-desktop",
        "plume-panel",
        "plume-launcher",
        "plume-dock",
        "plume-power",
    ] {
        if !is_executable(&self_dir.join(app)) {
            eprintln!(
                "plume: не найден {}/{app}. Проверьте установку или выполните make на хосте.",
                self_dir.display()
            );
            return ExitCode::from(1);
        }
    }

    let old_path = env::var("PATH").unwrap_or_default();
    let new_path = if old_path.is_empty() {
        self_dir.to_string_lossy().into_owned()
    } else {
        format!("{}:{old_path}", self_dir.display())
    };
    // SAFETY: single-threaded launcher before spawning children.
    unsafe { env::set_var("PATH", &new_path) };

    if !command_exists("wayfire") {
        eprintln!("plume: для запуска нужен Wayfire");
        return ExitCode::from(1);
    }

    let nested = env::var("PLUME_PRIVATE_DBUS").as_deref() == Ok("1")
        || env::var("WAYLAND_DISPLAY").is_ok_and(|v| !v.is_empty())
        || env::var("DISPLAY").is_ok_and(|v| !v.is_empty());
    unsafe { env::set_var("PLUME_NESTED", if nested { "1" } else { "0" }) };

    let rt_dir = match create_runtime_dir() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("plume: {e}");
            return ExitCode::from(1);
        }
    };
    let _cleanup = RtCleanup(rt_dir.clone());

    for sub in [
        "wayfire",
        "mako",
        "share/themes/Plume/gtk-3.0",
        "share/themes/Plume/gtk-4.0",
    ] {
        if fs::create_dir_all(rt_dir.join(sub)).is_err() {
            return ExitCode::from(1);
        }
    }

    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let host_cfg = env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.is_empty() && Path::new(s).is_absolute())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let _ = fs::create_dir_all(host_cfg.join("plume"));

    if env::var("PLUME_PRIVATE_DBUS").as_deref() == Ok("1") {
        let priv_cfg = rt_dir.join("config");
        unsafe { env::set_var("XDG_CONFIG_HOME", &priv_cfg) };
        let _ = fs::create_dir_all(priv_cfg.join("gtk-3.0"));
        let _ = fs::create_dir_all(priv_cfg.join("gtk-4.0"));
        for item in ["plume", "user-dirs.dirs", "user-dirs.locale", "gtk-3.0/bookmarks"] {
            let src = host_cfg.join(item);
            if src.exists() {
                let _ = symlink(&src, priv_cfg.join(item));
            }
        }
        let mime = host_cfg.join("mimeapps.list");
        if mime.is_file() {
            let _ = fs::copy(&mime, priv_cfg.join("mimeapps.list"));
        }
    }

    let cfg = host_cfg.join("plume");

    let mut decorator = "plumedecor";
    if !plugin_dir.join("libplumedecor.so").is_file()
        && !Path::new("/usr/lib/wayfire/libplumedecor.so").is_file()
        && !Path::new("/usr/lib64/wayfire/libplumedecor.so").is_file()
    {
        if plugin_dir.join("libgtkdecor.so").is_file()
            || Path::new("/usr/lib/wayfire/libgtkdecor.so").is_file()
            || Path::new("/usr/lib64/wayfire/libgtkdecor.so").is_file()
        {
            decorator = "gtkdecor";
        } else {
            decorator = "decoration";
        }
    }
    unsafe { env::set_var("PLUME_DECORATOR", decorator) };

    let access_cfg = cfg.join("accessibility.ini");
    let large_text = read_plume_pref(&access_cfg, "large_text", "false");
    let reduce_motion = read_plume_pref(&access_cfg, "reduce_motion", "false");
    let cursor_size_raw = read_plume_pref(&access_cfg, "cursor_size", "24");
    let cursor_size = cursor_size_raw
        .parse::<u32>()
        .ok()
        .filter(|&n| (16..=64).contains(&n))
        .unwrap_or(24)
        .to_string();

    let cur_env = env::var("XCURSOR_THEME").unwrap_or_default();
    let cursor_theme = if has_cursor_theme(&home, &cur_env) {
        cur_env
    } else if has_cursor_theme(&home, "Adwaita") {
        "Adwaita".to_owned()
    } else {
        "default".to_owned()
    };
    unsafe {
        env::set_var("XCURSOR_THEME", &cursor_theme);
        env::set_var("XCURSOR_SIZE", &cursor_size);
    }

    if (nested || Path::new("/sys/module/nvidia_drm").is_dir())
        && env::var("WLR_NO_HARDWARE_CURSORS").ok().filter(|s| !s.is_empty()).is_none()
    {
        unsafe { env::set_var("WLR_NO_HARDWARE_CURSORS", "1") };
    }

    unsafe {
        env::set_var("PLUME_ROOT", &root);
        env::set_var("PLUME_RUNTIME", &rt_dir);
    }

    if data_dir != Path::new("/usr/share") && command_exists("update-desktop-database") {
        let apps = rt_dir.join("share/applications");
        let _ = fs::create_dir_all(&apps);
        if let Ok(entries) = fs::read_dir(data_dir.join("applications")) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if let Some(s) = name.to_str()
                    && s.starts_with("plume-")
                    && s.ends_with(".desktop")
                    && entry.path().is_file()
                {
                    let _ = symlink(entry.path(), apps.join(s));
                }
            }
        }
        let _ = Command::new("update-desktop-database")
            .arg("-q")
            .arg(&apps)
            .status();
    }

    let xdg_data_prev = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    let xdg_cfg_prev = env::var("XDG_CONFIG_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/etc/xdg".to_owned());
    let wf_plugin_prev = env::var("WAYFIRE_PLUGIN_PATH").ok().filter(|s| !s.is_empty());
    let wf_xml_prev = env::var("WAYFIRE_PLUGIN_XML_PATH").ok().filter(|s| !s.is_empty());

    let mut wf_plugins = format!("{}:/usr/lib/wayfire:/usr/lib64/wayfire", plugin_dir.display());
    if let Some(prev) = wf_plugin_prev {
        wf_plugins.push(':');
        wf_plugins.push_str(&prev);
    }
    let mut wf_xml = format!("{}/wayfire/metadata:/usr/share/wayfire/metadata", data_dir.display());
    if let Some(prev) = wf_xml_prev {
        wf_xml.push(':');
        wf_xml.push_str(&prev);
    }

    unsafe {
        env::set_var(
            "XDG_DATA_DIRS",
            format!("{}/share:{}:{xdg_data_prev}", rt_dir.display(), data_dir.display()),
        );
        env::set_var(
            "XDG_CONFIG_DIRS",
            format!("{}/config:{xdg_cfg_prev}", root.display()),
        );
        env::set_var("XDG_CURRENT_DESKTOP", "Plume:wayfire:wlroots");
        env::set_var("XDG_SESSION_DESKTOP", "Plume");
        env::set_var("DESKTOP_SESSION", "plume");
        env::set_var("XDG_SESSION_TYPE", "wayland");
        env::set_var("WAYFIRE_PLUGIN_PATH", wf_plugins);
        env::set_var("WAYFIRE_PLUGIN_XML_PATH", wf_xml);
        if decorator != "decoration" {
            env::set_var("GTK_CSD", "0");
        }
        env::set_var("GSETTINGS_BACKEND", "keyfile");
        env::set_var("GTK_THEME", "Plume");
        if env::var("GSK_RENDERER").ok().filter(|s| !s.is_empty()).is_none() {
            env::set_var("GSK_RENDERER", if nested { "cairo" } else { "gl" });
        }
        env::remove_var("GDMSESSION");
        env::remove_var("GNOME_DESKTOP_SESSION_ID");
    }

    if command_exists("gsettings") {
        if has_gsettings_schema("org.gnome.desktop.wm.preferences") {
            let style_id = read_plume_pref(&cfg.join("theme.ini"), "style", "plume");
            let spec = plume::style::style_spec(plume::style::normalize_style(Some(&style_id)));
            set_gsetting(
                "org.gnome.desktop.wm.preferences",
                "button-layout",
                plume::style::gtk_button_layout(spec),
            );
        }
        if has_gsettings_schema("org.gnome.desktop.interface") {
            set_gsetting(
                "org.gnome.desktop.interface",
                "text-scaling-factor",
                if large_text == "true" { "1.25" } else { "1.0" },
            );
            set_gsetting(
                "org.gnome.desktop.interface",
                "enable-animations",
                if reduce_motion == "true" { "false" } else { "true" },
            );
        }
    }

    if !Command::new("plume-apply-theme")
        .arg("--no-reload")
        .status()
        .is_ok_and(|s| s.success())
    {
        eprintln!("plume: plume-apply-theme --no-reload failed");
        return ExitCode::from(1);
    }
    if !Command::new("plume-pinned")
        .arg("init")
        .status()
        .is_ok_and(|s| s.success())
    {
        eprintln!("plume: plume-pinned init failed");
        return ExitCode::from(1);
    }

    unsafe {
        signal(SIGTERM, forward_signal);
        signal(SIGINT, forward_signal);
        signal(SIGHUP, forward_signal);
    }

    let mut supervisor = match Command::new("plume-services").arg("run").spawn() {
        Ok(child) => child,
        Err(err) => {
            eprintln!("plume: plume-services: {err}");
            return ExitCode::from(1);
        }
    };
    let pidfd = rustix::process::Pid::from_raw(supervisor.id() as i32)
        .and_then(|pid| rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty()).ok());
    let mut sent_term = false;
    let status = if let Some(fd) = pidfd {
        loop {
            if STOP_REQUESTED.load(Ordering::SeqCst) && !sent_term {
                let _ = rustix::process::pidfd_send_signal(&fd, rustix::process::Signal::TERM);
                sent_term = true;
            }
            match supervisor.try_wait() {
                Ok(Some(st)) => break Ok(st),
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
                Err(err) => break Err(err),
            }
        }
    } else {
        loop {
            if STOP_REQUESTED.load(Ordering::SeqCst) && !sent_term {
                unsafe { kill(supervisor.id() as c_int, SIGTERM) };
                sent_term = true;
            }
            match supervisor.try_wait() {
                Ok(Some(st)) => break Ok(st),
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
                Err(err) => break Err(err),
            }
        }
    };

    match status {
        Ok(st) if st.success() => ExitCode::SUCCESS,
        Ok(st) => ExitCode::from(st.code().unwrap_or(1) as u8),
        Err(_) => ExitCode::from(1),
    }
}
