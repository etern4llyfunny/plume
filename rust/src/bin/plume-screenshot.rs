//! Screenshot capture helper (replaces `plume-screenshot`).

use gtk::glib;
use std::{
    env,
    fs::{self, File, OpenOptions},
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

fn pictures_dir() -> PathBuf {
    let home = env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"));
    let from_xdg = Command::new("xdg-user-dir")
        .arg("PICTURES")
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join("Pictures"));
    if from_xdg != home {
        from_xdg
    } else {
        home.join("Pictures")
    }
}

fn create_unique_png(dir: &Path) -> Option<PathBuf> {
    let stamp = glib::DateTime::now_local()
        .ok()
        .and_then(|dt| dt.format("%Y%m%d-%H%M%S").ok())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "00000000-000000".to_owned());
    for _ in 0..32 {
        let rand = glib::uuid_string_random();
        let suffix: String = rand
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(6)
            .collect();
        let cand = dir.join(format!("plume-{stamp}-{suffix}.png"));
        if OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&cand)
            .is_ok()
        {
            return Some(cand);
        }
    }
    None
}

fn notify(message: &str) {
    let _ = Command::new("notify-send")
        .args(["Plume", message])
        .status();
}

fn main() -> ExitCode {
    let mode = env::args().nth(1).unwrap_or_else(|| "full".to_owned());
    if !matches!(mode.as_str(), "full" | "area" | "open") {
        eprintln!("plume-screenshot: неизвестный режим «{mode}» (full|area|open)");
        return ExitCode::from(2);
    }
    let dir = pictures_dir().join("Screenshots");
    if fs::create_dir_all(&dir).is_err() {
        notify("Не удалось создать папку для скриншотов");
        return ExitCode::from(1);
    }

    if mode == "open" {
        let err = Command::new("plume-files").arg(&dir).exec();
        eprintln!("plume-screenshot: plume-files: {err}");
        return ExitCode::from(1);
    }

    let mut grim_args: Vec<String> = Vec::new();
    if mode == "area" {
        let out = match Command::new("slurp")
            .args(["-b", "#13161c99", "-c", "#2f7fe6ff", "-w", "1"])
            .output()
        {
            Ok(out) => out,
            Err(err) => {
                eprintln!("plume-screenshot: slurp: {err}");
                notify("Для выбора области нужен slurp");
                return ExitCode::from(1);
            }
        };
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            if out.status.code() == Some(1)
                && (stderr.trim().is_empty() || stderr.contains("selection cancelled"))
            {
                return ExitCode::SUCCESS;
            }
            eprintln!("plume-screenshot: slurp: {}", stderr.trim());
            notify("Не удалось выбрать область снимка");
            return ExitCode::from(1);
        }
        let geom = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if geom.is_empty() {
            return ExitCode::SUCCESS;
        }
        grim_args.push("-g".to_owned());
        grim_args.push(geom);
    }

    let Some(file_path) = create_unique_png(&dir) else {
        notify("Не удалось создать файл скриншота");
        return ExitCode::from(1);
    };

    let grim_status = Command::new("grim")
        .args(&grim_args)
        .arg(&file_path)
        .status();
    if !grim_status.as_ref().is_ok_and(|s| s.success()) {
        let _ = fs::remove_file(&file_path);
        match grim_status {
            Err(err) => {
                eprintln!("plume-screenshot: grim: {err}");
                notify("Для создания скриншота нужен grim");
            }
            Ok(_) => notify("Не удалось сделать снимок экрана"),
        }
        return ExitCode::from(1);
    }

    let basename = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("screenshot.png");

    let copied = File::open(&file_path).ok().is_some_and(|f| {
        Command::new("wl-copy")
            .args(["--type", "image/png"])
            .stdin(Stdio::from(f))
            .status()
            .is_ok_and(|s| s.success())
    });

    if copied {
        notify(&format!("Скриншот сохранён и скопирован: {basename}"));
        ExitCode::SUCCESS
    } else {
        notify(&format!(
            "Скриншот сохранён, но не скопирован в буфер: {basename}"
        ));
        ExitCode::from(1)
    }
}
