//! Wayfire workspace query and switcher for Waybar (replaces `plume-ws`).

use plume::{
    json::Value,
    runtime::{call, request},
};
use std::{env, process::ExitCode};

fn focused_output() -> Result<Value, String> {
    let reply = call("window-rules/get-focused-output", None)?;
    if let Some(info) = reply.get("info")
        && info.as_object().is_some_and(|o| !o.is_empty())
    {
        return Ok(info.clone());
    }
    let outputs = call("window-rules/list-outputs", None)?;
    if let Some(first) = outputs.as_array().and_then(|a| a.first()) {
        return Ok(first.clone());
    }
    Err("No outputs".to_owned())
}

fn ws_label(idx: i64, active: bool, style: &str) -> String {
    match style {
        "dots" => if active { "●" } else { "○" }.to_owned(),
        "bars" => if active { "▬" } else { "─" }.to_owned(),
        "diamonds" => if active { "◆" } else { "◇" }.to_owned(),
        "roman" => match idx {
            1 => "I",
            2 => "II",
            3 => "III",
            4 => "IV",
            _ => "V",
        }
        .to_owned(),
        _ => idx.to_string(),
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    if args.len() == 1 && args[0] == "current" {
        let output = focused_output()?;
        let ws = output.get("workspace");
        let x = ws.and_then(|w| w.get("x")).and_then(Value::as_i64);
        let y = match ws.and_then(|w| w.get("y")) {
            None => Some(0),
            Some(v) => v.as_i64(),
        };
        let Some(x) = x.filter(|&v| (0..5).contains(&v) && y == Some(0)) else {
            return Ok(ExitCode::from(1));
        };
        println!("{}", x + 1);
        return Ok(ExitCode::SUCCESS);
    }
    if args.len() < 2 || args.len() > 3 {
        return Ok(ExitCode::from(1));
    }
    let cmd = args[0].as_str();
    let idx_str = args[1].as_str();
    let style = args.get(2).map(String::as_str).unwrap_or("numbers");
    if !matches!(cmd, "set" | "get") || !matches!(idx_str, "1" | "2" | "3" | "4" | "5") {
        return Ok(ExitCode::from(2));
    }
    if args.len() == 3 && cmd != "get" {
        return Ok(ExitCode::from(2));
    }
    let idx: i64 = idx_str.parse().unwrap();
    let output = focused_output()?;

    if cmd == "set" {
        let Some(output_id) = output.get("id").cloned() else {
            return Ok(ExitCode::from(1));
        };
        let result = call(
            "vswitch/set-workspace",
            Some(Value::obj(vec![
                ("x", Value::Int(idx - 1)),
                ("y", Value::Int(0)),
                ("output-id", output_id),
            ])),
        )?;
        if !result.is_object()
            || result
                .get("error")
                .is_some_and(|e| !matches!(e, Value::Null | Value::Bool(false)))
        {
            return Ok(ExitCode::from(1));
        }
        request("workspace", Vec::new());
    } else {
        let ws = output.get("workspace");
        let cur_x = ws.and_then(|w| w.get("x")).and_then(Value::as_i64).unwrap_or(-1);
        let cur_y = ws.and_then(|w| w.get("y")).and_then(Value::as_i64).unwrap_or(0);
        let active = cur_x == idx - 1 && cur_y == 0;
        let cls = if active { "active" } else { "" };
        let payload = Value::obj(vec![
            ("text", Value::Str(ws_label(idx, active, style))),
            ("class", Value::Str(cls.to_owned())),
        ]);
        println!("{}", payload.to_compact_string());
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(_) => {
            if matches!(args.len(), 2 | 3) && args[0] == "get" {
                let idx = args[1].parse::<i64>().unwrap_or(1);
                let style = args.get(2).map(String::as_str).unwrap_or("numbers");
                let payload = Value::obj(vec![
                    ("text", Value::Str(ws_label(idx, false, style))),
                    ("class", Value::Str("unavailable".to_owned())),
                ]);
                println!("{}", payload.to_compact_string());
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
    }
}
