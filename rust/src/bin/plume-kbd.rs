//! Keyboard layout indicator and switcher for Waybar (replaces `plume-kbd`).

use plume::{
    json::Value,
    runtime::{call, request},
};
use std::{env, process::ExitCode};

fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn main() -> ExitCode {
    let cmd = env::args_os().nth(1);
    if cmd.as_deref() == Some(std::ffi::OsStr::new("next")) {
        let Ok(reply) = call("plume/next-layout", None) else {
            return ExitCode::from(1);
        };
        if reply
            .get("error")
            .is_some_and(|e| !matches!(e, Value::Null | Value::Bool(false)))
        {
            return ExitCode::from(1);
        }
        request("keyboard", Vec::new());
        return ExitCode::SUCCESS;
    }
    if cmd.is_some() && cmd.as_deref() != Some(std::ffi::OsStr::new("get")) {
        eprintln!("plume-kbd: ожидалось get или next");
        return ExitCode::from(2);
    }

    let info = match call("plume/get-keyboard", None) {
        Ok(v) if v
            .get("error")
            .is_none_or(|e| matches!(e, Value::Null | Value::Bool(false))) =>
        {
            v
        }
        _ => {
            let payload = Value::obj(vec![
                ("text", Value::Str("?".to_owned())),
                ("tooltip", Value::Str("Раскладка недоступна".to_owned())),
                ("class", Value::Str("unavailable".to_owned())),
            ]);
            println!("{}", payload.to_compact_string());
            return ExitCode::SUCCESS;
        }
    };
    let code_opt = info
        .get("code")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let (code, name, unavailable) = match code_opt {
        Some(c) => (
            c,
            info.get("name").and_then(Value::as_str).unwrap_or(""),
            false,
        ),
        None => ("?", "Неизвестно", true),
    };
    let caps = info
        .get("caps")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let code_esc = escape_markup(code);
    let name_esc = escape_markup(name);
    let text = if caps {
        format!("{code_esc} 󰘲")
    } else {
        code_esc
    };
    let mut tooltip = format!("Раскладка: {name_esc}\nКлик — переключить язык");
    if caps {
        tooltip.push_str("\nCaps Lock включён");
    }
    let class = if unavailable {
        "unavailable"
    } else if caps {
        "caps"
    } else {
        ""
    };
    let payload = Value::obj(vec![
        ("text", Value::Str(text)),
        ("tooltip", Value::Str(tooltip)),
        ("class", Value::Str(class.to_owned())),
    ]);
    println!("{}", payload.to_compact_string());
    ExitCode::SUCCESS
}
