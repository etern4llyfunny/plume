//! Keyboard layout indicator and switcher for Waybar (replaces `plume-kbd`).

use plume::{
    json::Value,
    runtime::{call, request},
};
use std::{env, process::ExitCode};

fn main() -> ExitCode {
    let cmd = env::args().nth(1).unwrap_or_else(|| "get".to_owned());
    if cmd == "next" {
        if call("plume/next-layout", None).is_err() {
            return ExitCode::from(1);
        }
        request("keyboard", Vec::new());
        return ExitCode::SUCCESS;
    }

    let info = call("plume/get-keyboard", None).unwrap_or_else(|_| Value::Object(Vec::new()));
    let code = info
        .get("code")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let (code, name) = match code {
        Some(c) => (
            c,
            info.get("name").and_then(Value::as_str).unwrap_or(""),
        ),
        None => ("EN", "English (US)"),
    };
    let caps = info
        .get("caps")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let text = if caps {
        format!("{code} 󰘲")
    } else {
        code.to_owned()
    };
    let mut tooltip = format!("Раскладка: {name}\nКлик — переключить язык");
    if caps {
        tooltip.push_str("\nCaps Lock включён");
    }
    let payload = Value::obj(vec![
        ("text", Value::Str(text)),
        ("tooltip", Value::Str(tooltip)),
        ("class", Value::Str(if caps { "caps" } else { "" }.to_owned())),
    ]);
    println!("{}", payload.to_compact_string());
    ExitCode::SUCCESS
}
