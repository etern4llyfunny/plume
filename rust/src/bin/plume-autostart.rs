#![forbid(unsafe_code)]

use gtk::{gio, prelude::*};
use std::{env, ffi::OsStr, process::ExitCode};

#[derive(Debug, Eq, PartialEq)]
enum Mode {
    Launch,
    DryRun,
    Invalid,
}

fn parse_mode(args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Mode {
    let mut iter = args.into_iter();
    match (iter.next(), iter.next()) {
        (None, _) => Mode::Launch,
        (Some(flag), None) if flag.as_ref() == OsStr::new("--dry-run") => Mode::DryRun,
        _ => Mode::Invalid,
    }
}

fn main() -> ExitCode {
    let dry_run = match parse_mode(env::args_os().skip(1)) {
        Mode::Launch => false,
        Mode::DryRun => true,
        Mode::Invalid => return ExitCode::from(2),
    };
    if !dry_run && env::var("PLUME_NESTED").as_deref() == Ok("1") {
        return ExitCode::SUCCESS;
    }
    for entry in plume::startup_entries() {
        if !entry.enabled {
            continue;
        }
        let path = entry
            .path
            .as_deref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        if dry_run {
            println!("{path}");
            continue;
        }
        if let Err(error) = entry.app.launch(&[], gio::AppLaunchContext::NONE) {
            eprintln!("Автозапуск {path}: {error}");
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_accepts_only_no_args_or_dry_run() {
        assert_eq!(parse_mode(std::iter::empty::<&str>()), Mode::Launch);
        assert_eq!(parse_mode(["--dry-run"]), Mode::DryRun);
        assert_eq!(parse_mode(["--dry-run", "extra"]), Mode::Invalid);
        assert_eq!(parse_mode(["--unknown"]), Mode::Invalid);
    }
}
