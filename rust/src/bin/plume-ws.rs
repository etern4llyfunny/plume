//! Wayfire workspace query and switcher for Waybar (replaces `plume-ws`).

use plume::{
    json::Value,
    runtime::{call, request},
};
use std::{env, process::ExitCode};

fn focused_output() -> Result<Value, String> {
    let reply = call("window-rules/get-focused-output", None)?;
    if let Some(info) = reply.get("info")
        && info.is_object()
    {
        return Ok(info.clone());
    }
    let outputs = call("window-rules/list-outputs", None)?;
    if let Some(first) = outputs.as_array().and_then(|a| a.first()) {
        return Ok(first.clone());
    }
    Ok(Value::Object(Vec::new()))
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    if args.len() == 1 && args[0] == "current" {
        let output = focused_output()?;
        let ws = output.get("workspace");
        let x = ws.and_then(|w| w.get("x")).and_then(Value::as_i64);
        let y = ws
            .and_then(|w| w.get("y"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let Some(x) = x.filter(|&v| (0..5).contains(&v) && y == 0) else {
            return Ok(ExitCode::from(1));
        };
        println!("{}", x + 1);
        return Ok(ExitCode::SUCCESS);
    }
    if args.len() != 2 {
        return Ok(ExitCode::from(1));
    }
    let cmd = args[0].as_str();
    let idx_str = args[1].as_str();
    if !matches!(cmd, "set" | "get") || !matches!(idx_str, "1" | "2" | "3" | "4" | "5") {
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
        if result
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
        let cls = if cur_x == idx - 1 && cur_y == 0 { "active" } else { "" };
        let payload = Value::obj(vec![
            ("text", Value::Str(idx.to_string())),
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
            if args.len() == 2 && args[0] == "get" {
                let payload = Value::obj(vec![
                    ("text", Value::Str(args[1].clone())),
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
