//! Display modes, preview handshake, and profile restore (replaces `plume-displays`).

use gtk::glib;
use plume::{
    json::{self, Value},
    runtime::{config_dir, run_command_timeout, write_changed},
};
use std::{
    collections::{BTreeMap, HashSet},
    env,
    ffi::c_int,
    fs,
    io::Read,
    os::fd::AsRawFd,
    path::PathBuf,
    process::{Command, ExitCode},
    time::{Duration, Instant},
};

const SCALES: &[&str] = &["1", "1.25", "1.5", "1.75", "2"];
const TRANSFORMS: &[&str] = &[
    "normal",
    "90",
    "180",
    "270",
    "flipped",
    "flipped-90",
    "flipped-180",
    "flipped-270",
];

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

const POLLIN: i16 = 0x0001;

unsafe extern "C" {
    fn poll(fds: *mut PollFd, nfds: usize, timeout: c_int) -> c_int;
}

fn prefs_path() -> PathBuf {
    config_dir().join("displays.json")
}

fn randr(args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("wlr-randr");
    cmd.args(args).env("LC_ALL", "C");
    let out = run_command_timeout(&mut cmd, Duration::from_secs(4), true)
        .map_err(|e| format!("wlr-randr: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if err.is_empty() {
            "wlr-randr завершился с ошибкой".to_owned()
        } else {
            err
        });
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

fn outputs() -> Result<BTreeMap<String, Value>, String> {
    let raw = randr(&["--json"])?;
    let parsed = json::parse(&raw)?;
    let arr = parsed
        .as_array()
        .ok_or_else(|| "Некорректный ответ wlr-randr".to_owned())?;
    let mut map = BTreeMap::new();
    for item in arr {
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "У выхода отсутствует name".to_owned())?;
        map.insert(name.to_owned(), item.clone());
    }
    Ok(map)
}

fn fingerprint(devices: &BTreeMap<String, Value>) -> String {
    let mut names = Vec::with_capacity(devices.len());
    for (name, out) in devices {
        names.push(Value::Array(vec![
            Value::Str(name.clone()),
            out.get("make").cloned().unwrap_or(Value::Null),
            out.get("model").cloned().unwrap_or(Value::Null),
            out.get("serial").cloned().unwrap_or(Value::Null),
        ]));
    }
    let payload = Value::Array(names).to_python_ascii();
    let mut sum = glib::Checksum::new(glib::ChecksumType::Sha256).expect("sha256");
    sum.update(payload.as_bytes());
    sum.string().map(|s| s.to_string()).unwrap_or_default()
}

type ModeKey = (i64, i64, i64);

fn modes_list(output: &Value) -> Result<Vec<(ModeKey, bool)>, String> {
    let arr = output
        .get("modes")
        .and_then(Value::as_array)
        .ok_or_else(|| "Отсутствуют modes".to_owned())?;
    let mut out = Vec::new();
    for m in arr {
        let w = m
            .get("width")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0 && *v <= 65535.0)
            .ok_or_else(|| "Некорректный width".to_owned())? as i64;
        let h = m
            .get("height")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0 && *v <= 65535.0)
            .ok_or_else(|| "Некорректный height".to_owned())? as i64;
        let refresh = m
            .get("refresh")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v >= 0.0 && *v <= 1000.0)
            .ok_or_else(|| "Некорректный refresh".to_owned())?;
        let mhz = (refresh * 1000.0).round() as i64;
        let current = m.get("current").and_then(Value::as_bool).unwrap_or(false);
        if let Some(existing) = out.iter_mut().find(|(k, _)| *k == (w, h, mhz)) {
            existing.1 |= current;
        } else {
            out.push(((w, h, mhz), current));
        }
    }
    Ok(out)
}

fn current_mode(output: &Value) -> Result<Option<ModeKey>, String> {
    Ok(modes_list(output)?
        .into_iter()
        .find(|(_, cur)| *cur)
        .map(|(k, _)| k))
}

fn right_edge(output: &Value) -> Result<f64, String> {
    let (mut width, height, _) = current_mode(output)?.unwrap_or((0, 0, 0));
    let transform = output
        .get("transform")
        .and_then(Value::as_str)
        .unwrap_or("normal");
    if transform.ends_with("90") || transform.ends_with("270") {
        width = height;
    }
    let pos_x = output
        .get("position")
        .and_then(|p| p.get("x"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let scale = output
        .get("scale")
        .and_then(Value::as_f64)
        .filter(|&s| s > 0.0)
        .unwrap_or(1.0);
    Ok(pos_x + (width as f64) / scale)
}

fn format_scale_num(val: &Value) -> String {
    match val {
        Value::Int(n) => n.to_string(),
        Value::Float(f) => format!("{f}"),
        _ => "1".to_owned(),
    }
}

fn list_outputs(devices: &BTreeMap<String, Value>) -> Result<(), String> {
    for (index, (name, out)) in devices.iter().enumerate() {
        if name.contains(['\r', '\n', '\\']) {
            continue;
        }
        let mut parts = Vec::new();
        if let Some(make) = out.get("make").and_then(Value::as_str)
            && !make.is_empty()
        {
            parts.push(make);
        }
        if let Some(model) = out.get("model").and_then(Value::as_str)
            && !model.is_empty()
        {
            parts.push(model);
        }
        let title = parts
            .join(" ")
            .replace('\\', "\\\\")
            .replace(['\n', '\r'], " ");
        println!("[Monitor {index}]\nname={name}\ntitle={title}");
        let enabled = out
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !enabled {
            println!("enabled=false");
            continue;
        }
        let scale = out
            .get("scale")
            .map(format_scale_num)
            .unwrap_or_else(|| "1".to_owned());
        let transform = out
            .get("transform")
            .and_then(Value::as_str)
            .unwrap_or("normal");
        println!("enabled=true\nscale={scale}\ntransform={transform}");
        if let Some((w, h, mhz)) = current_mode(out)? {
            println!("current={w};{h};{mhz}");
        }
        let mut flat = Vec::new();
        for ((w, h, mhz), _) in modes_list(out)? {
            if mhz > 0 {
                flat.push(w.to_string());
                flat.push(h.to_string());
                flat.push(mhz.to_string());
            }
        }
        println!("modes={}", flat.join(";"));
    }
    Ok(())
}

fn load_profiles() -> Value {
    fs::read_to_string(prefs_path())
        .ok()
        .and_then(|raw| json::parse(&raw).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| Value::Object(Vec::new()))
}

fn snapshot(devices: &BTreeMap<String, Value>) -> Result<Value, String> {
    let mut profile = Vec::new();
    let mut any_enabled = false;
    for (name, out) in devices {
        let enabled = out
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !enabled {
            profile.push((
                name.clone(),
                Value::obj(vec![("enabled", Value::Bool(false))]),
            ));
            continue;
        }
        any_enabled = true;
        let mode_val = match current_mode(out)? {
            Some((w, h, mhz)) => Value::Array(vec![
                Value::Int(w),
                Value::Int(h),
                Value::Int(mhz),
            ]),
            None => Value::Null,
        };
        let pos = out
            .get("position")
            .ok_or_else(|| "Нет position".to_owned())?;
        let x = pos
            .get("x")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
            .map(|v| v.round() as i64)
            .ok_or_else(|| "Нет position.x".to_owned())?;
        let y = pos
            .get("y")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite())
            .map(|v| v.round() as i64)
            .ok_or_else(|| "Нет position.y".to_owned())?;
        let scale = out.get("scale").cloned().unwrap_or(Value::Int(1));
        let transform = out
            .get("transform")
            .cloned()
            .unwrap_or_else(|| Value::Str("normal".to_owned()));
        profile.push((
            name.clone(),
            Value::obj(vec![
                ("mode", mode_val),
                ("scale", scale),
                ("position", Value::Array(vec![Value::Int(x), Value::Int(y)])),
                ("transform", transform),
            ]),
        ));
    }
    if !any_enabled {
        return Err("Нет активных дисплеев".to_owned());
    }
    Ok(Value::Object(profile))
}

fn profile_matches_by_id(
    profiles: &Value,
    devices: &BTreeMap<String, Value>,
) -> Option<Value> {
    let mut current_ids: BTreeMap<(String, String, String), String> = BTreeMap::new();
    for (name, out) in devices {
        let make = out.get("make").and_then(Value::as_str).unwrap_or("");
        let model = out.get("model").and_then(Value::as_str).unwrap_or("");
        let serial = out.get("serial").and_then(Value::as_str).unwrap_or("");
        if serial.is_empty() || (make.is_empty() && model.is_empty()) {
            return None;
        }
        let key = (make.to_owned(), model.to_owned(), serial.to_owned());
        if current_ids.insert(key, name.clone()).is_some() {
            return None;
        }
    }
    if current_ids.is_empty() {
        return None;
    }
    let meta = profiles.get("_meta")?;
    let mut matched_profile: Option<Value> = None;
    for (fp, prof) in profiles.as_object()? {
        if fp == "_meta" || !prof.as_object().is_some_and(|o| !o.is_empty()) {
            continue;
        }
        let Some(id_map) = meta.get(fp).and_then(Value::as_object) else {
            continue;
        };
        if id_map.len() != current_ids.len() {
            continue;
        }
        let mut remapped = Vec::with_capacity(current_ids.len());
        let mut ok = true;
        for (saved_name, saved_id) in id_map {
            let Some(arr) = saved_id.as_array().filter(|a| a.len() == 3) else {
                ok = false;
                break;
            };
            let (Some(mk), Some(md), Some(sr)) =
                (arr[0].as_str(), arr[1].as_str(), arr[2].as_str())
            else {
                ok = false;
                break;
            };
            let key = (mk.to_owned(), md.to_owned(), sr.to_owned());
            let (Some(cur_name), Some(entry)) = (current_ids.get(&key), prof.get(saved_name))
            else {
                ok = false;
                break;
            };
            remapped.push((cur_name.clone(), entry.clone()));
        }
        if ok && remapped.len() == current_ids.len() {
            if matched_profile.is_some() {
                return None;
            }
            matched_profile = Some(Value::Object(remapped));
        }
    }
    matched_profile
}

fn identity_map(devices: &BTreeMap<String, Value>) -> Option<Value> {
    let mut entries = Vec::with_capacity(devices.len());
    let mut seen = HashSet::new();
    for (name, out) in devices {
        let make = out.get("make").and_then(Value::as_str).unwrap_or("");
        let model = out.get("model").and_then(Value::as_str).unwrap_or("");
        let serial = out.get("serial").and_then(Value::as_str).unwrap_or("");
        if serial.is_empty() || (make.is_empty() && model.is_empty()) {
            return None;
        }
        let key = (make.to_owned(), model.to_owned(), serial.to_owned());
        if !seen.insert(key) {
            return None;
        }
        entries.push((
            name.clone(),
            Value::Array(vec![
                Value::Str(make.to_owned()),
                Value::Str(model.to_owned()),
                Value::Str(serial.to_owned()),
            ]),
        ));
    }
    (!entries.is_empty()).then_some(Value::Object(entries))
}

fn find_matching_profile(profiles: &Value, devices: &BTreeMap<String, Value>) -> Option<Value> {
    let fp = fingerprint(devices);
    if let Some(profile) = profiles
        .get(&fp)
        .filter(|v| v.as_object().is_some_and(|o| !o.is_empty()))
    {
        return Some(profile.clone());
    }
    profile_matches_by_id(profiles, devices)
}

fn save(devices: &BTreeMap<String, Value>) -> Result<(), String> {
    if env::var_os("PLUME_NESTED").as_deref() == Some("1".as_ref()) {
        return Ok(());
    }
    let fp = fingerprint(devices);
    let profile = snapshot(devices)?;
    let mut profiles = load_profiles();
    profiles.insert(fp.clone(), profile);
    if let Some(ids) = identity_map(devices) {
        let mut meta = profiles
            .get("_meta")
            .filter(|v| v.is_object())
            .cloned()
            .unwrap_or_else(|| Value::Object(Vec::new()));
        let mut new_set: Vec<String> = ids
            .as_object()
            .into_iter()
            .flatten()
            .map(|(_, v)| v.to_python_ascii())
            .collect();
        new_set.sort();
        let stale_fps: Vec<String> = meta
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| {
                if k == &fp {
                    return None;
                }
                let mut other: Vec<String> = v
                    .as_object()?
                    .iter()
                    .map(|(_, val)| val.to_python_ascii())
                    .collect();
                other.sort();
                (other == new_set).then(|| k.clone())
            })
            .collect();
        for old_fp in stale_fps {
            meta.remove(&old_fp);
            profiles.remove(&old_fp);
        }
        meta.insert(fp, ids);
        profiles.insert("_meta".to_owned(), meta);
    }
    write_changed(&prefs_path(), &profiles.to_pretty_string()).map_err(|e| e.to_string())?;
    Ok(())
}

fn mode_arg(mode: ModeKey) -> String {
    let (w, h, mhz) = mode;
    format!("{w}x{h}@{:.3}Hz", (mhz as f64) / 1000.0)
}

fn layout_args(profile: &Value, devices: &BTreeMap<String, Value>) -> Result<Vec<String>, String> {
    let mut args = Vec::new();
    let mut active = 0usize;
    for (name, output) in devices {
        let out_enabled = output
            .get("enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let prefs = profile.get(name);
        if prefs.is_none() && !out_enabled {
            continue;
        }
        let Some(prefs) = prefs.filter(|v| v.is_object()) else {
            return Ok(Vec::new());
        };
        if prefs.get("enabled") == Some(&Value::Bool(false)) {
            if out_enabled {
                args.extend(["--output".to_owned(), name.clone(), "--off".to_owned()]);
            }
            continue;
        }
        active += 1;
        let available: HashSet<ModeKey> = modes_list(output)?.into_iter().map(|(k, _)| k).collect();
        let parsed_mode = match prefs.get("mode") {
            None | Some(Value::Null) => None,
            Some(Value::Array(arr)) if arr.len() == 3 => {
                let (Some(w), Some(h), Some(mhz)) =
                    (arr[0].as_i64(), arr[1].as_i64(), arr[2].as_i64())
                else {
                    return Ok(Vec::new());
                };
                if available.is_empty() || available.contains(&(w, h, mhz)) {
                    Some((w, h, mhz))
                } else {
                    available
                        .iter()
                        .copied()
                        .filter(|&(aw, ah, amhz)| aw == w && ah == h && amhz.abs_diff(mhz) <= 500)
                        .min_by_key(|&(_, _, amhz)| amhz.abs_diff(mhz))
                }
            }
            Some(_) => return Ok(Vec::new()),
        };
        let Some(scale) = prefs.get("scale").and_then(Value::as_f64) else {
            return Ok(Vec::new());
        };
        let Some(pos) = prefs.get("position").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        if pos.len() != 2 {
            return Ok(Vec::new());
        }
        let (Some(x), Some(y)) = (pos[0].as_i64(), pos[1].as_i64()) else {
            return Ok(Vec::new());
        };
        let Some(transform) = prefs.get("transform").and_then(Value::as_str) else {
            return Ok(Vec::new());
        };
        if !(0.5..=4.0).contains(&scale)
            || !TRANSFORMS.contains(&transform)
            || !(-65535..=65535).contains(&x)
            || !(-65535..=65535).contains(&y)
        {
            return Ok(Vec::new());
        }
        args.extend(["--output".to_owned(), name.clone()]);
        if !out_enabled {
            args.push("--on".to_owned());
        }
        args.extend([
            "--scale".to_owned(),
            format!("{scale}"),
            "--pos".to_owned(),
            format!("{x},{y}"),
            "--transform".to_owned(),
            transform.to_owned(),
        ]);
        if let Some(m) = parsed_mode
            && m.2 > 0
            && !available.is_empty()
            && Some(m) != current_mode(output)?
        {
            args.extend(["--mode".to_owned(), mode_arg(m)]);
        }
    }
    Ok(if active > 0 { args } else { Vec::new() })
}

fn randr_owned(args: &[String]) -> Result<String, String> {
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    randr(&refs)
}

fn restore_once() -> Result<bool, String> {
    if env::var_os("PLUME_NESTED").as_deref() == Some("1".as_ref()) || !prefs_path().is_file() {
        return Ok(true);
    }
    let devices = outputs()?;
    if devices.is_empty() {
        return Ok(false);
    }
    let profiles = load_profiles();
    let Some(profile) = find_matching_profile(&profiles, &devices) else {
        return Ok(false);
    };
    let args = layout_args(&profile, &devices)?;
    if !args.is_empty() {
        let mut dry = vec!["--dryrun".to_owned()];
        dry.extend(args.iter().cloned());
        randr_owned(&dry)?;
        randr_owned(&args)?;
    }
    Ok(true)
}

fn restore(wait: bool) -> Result<(), String> {
    if !wait {
        return restore_once().map(|_| ());
    }
    if env::var_os("PLUME_NESTED").as_deref() == Some("1".as_ref()) || !prefs_path().is_file() {
        return Ok(());
    }
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        let last_err = match restore_once() {
            Ok(true) => return Ok(()),
            Ok(false) => None,
            Err(err) => Some(err),
        };
        if Instant::now() >= deadline {
            return match last_err {
                Some(err) => Err(err),
                None => Ok(()),
            };
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn rollback(before: &BTreeMap<String, Value>, name: &str) -> Result<(), String> {
    let devices = outputs()?;
    let Some(now_out) = devices.get(name) else {
        return Ok(());
    };
    let Some(old_out) = before.get(name) else {
        return Ok(());
    };
    let mut single_now = BTreeMap::new();
    single_now.insert(name.to_owned(), now_out.clone());
    let mut single_old = BTreeMap::new();
    single_old.insert(name.to_owned(), old_out.clone());
    if fingerprint(&single_now) != fingerprint(&single_old) {
        return Ok(());
    }
    if fingerprint(&devices) == fingerprint(before) {
        let orig_all = snapshot(before)?;
        let args = layout_args(&orig_all, &devices)?;
        if !args.is_empty() {
            randr_owned(&args)?;
            return Ok(());
        }
    }
    let original = snapshot(before)?
        .get(name)
        .cloned()
        .ok_or_else(|| "Нет исходного состояния".to_owned())?;
    let mut single_dev = BTreeMap::new();
    single_dev.insert(name.to_owned(), now_out.clone());
    let mut single_prof = Value::Object(Vec::new());
    single_prof.insert(name.to_owned(), original);
    let args = layout_args(&single_prof, &single_dev)?;
    if !args.is_empty() {
        randr_owned(&args)?;
    }
    Ok(())
}

fn wait_for_confirm() -> bool {
    let stdin = std::io::stdin();
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut pfd = PollFd {
        fd: stdin.as_raw_fd(),
        events: POLLIN,
        revents: 0,
    };
    loop {
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        let rem_ms = deadline
            .saturating_duration_since(now)
            .as_millis()
            .clamp(1, c_int::MAX as u128) as c_int;
        let rc = unsafe { poll(&mut pfd, 1, rem_ms) };
        if rc > 0 {
            let mut byte = [0u8; 1];
            if stdin.lock().read(&mut byte).ok() == Some(1) {
                return byte[0] == b'1';
            }
            return false;
        }
        if rc == 0 {
            return false;
        }
        if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return false;
        }
    }
}

fn preview(name: &str, option: &str, value: &str) -> Result<(), String> {
    let before = outputs()?;
    let output = before
        .get(name)
        .ok_or_else(|| format!("Дисплей {name} не найден"))?;
    let out_enabled = output
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let mut args = vec!["--output".to_owned(), name.to_owned()];

    if option == "enabled" && matches!(value, "on" | "off") {
        let want_on = value == "on";
        if out_enabled == want_on {
            return Err("Дисплей уже в этом состоянии".to_owned());
        }
        let active_count = before
            .values()
            .filter(|o| o.get("enabled").and_then(Value::as_bool).unwrap_or(false))
            .count();
        if !want_on && active_count < 2 {
            return Err("Нельзя выключить единственный активный дисплей".to_owned());
        }
        args.push(format!("--{value}"));
        if want_on {
            let mut best: Option<(f64, String)> = None;
            for (other_name, other) in &before {
                if other
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    let edge = right_edge(other)?;
                    if best.as_ref().is_none_or(|(b, _)| edge > *b) {
                        best = Some((edge, other_name.clone()));
                    }
                }
            }
            if let Some((_, neighbor)) = best {
                args.extend(["--right-of".to_owned(), neighbor]);
            }
        }
    } else if !out_enabled {
        return Err("Дисплей выключен".to_owned());
    } else if option == "scale" && SCALES.contains(&value) {
        args.extend(["--scale".to_owned(), value.to_owned()]);
    } else if option == "transform" && TRANSFORMS.contains(&value) {
        args.extend(["--transform".to_owned(), value.to_owned()]);
    } else if option == "mode" {
        let original_mode = current_mode(output)?;
        let valid_modes: HashSet<String> = modes_list(output)?
            .into_iter()
            .filter(|(m, _)| m.2 != 0)
            .map(|(m, _)| mode_arg(m))
            .collect();
        if original_mode.is_none_or(|m| m.2 == 0) || !valid_modes.contains(value) {
            return Err("Недоступный режим дисплея".to_owned());
        }
        args.extend(["--mode".to_owned(), value.to_owned()]);
    } else {
        return Err("Неверный параметр дисплея".to_owned());
    }

    let mut dry = vec!["--dryrun".to_owned()];
    dry.extend(args.iter().cloned());
    randr_owned(&dry)?;

    let mut confirmed = false;
    let outcome = (|| -> Result<(), String> {
        randr_owned(&args)?;
        println!("ready");
        let _ = std::io::Write::flush(&mut std::io::stdout());
        if wait_for_confirm() {
            let after = outputs()?;
            let after_out = after
                .get(name)
                .ok_or_else(|| "Компоновка дисплеев изменилась".to_owned())?;
            let accepted = match option {
                "scale" => {
                    let want: f64 = value.parse().unwrap_or(0.0);
                    let got = after_out.get("scale").and_then(Value::as_f64).unwrap_or(-1.0);
                    (want - got).abs() <= 0.01
                }
                "mode" => current_mode(after_out)?.is_some_and(|m| mode_arg(m) == value),
                "transform" => after_out.get("transform").and_then(Value::as_str) == Some(value),
                _ => {
                    after_out.get("enabled").and_then(Value::as_bool)
                        == Some(value == "on")
                }
            };
            if !accepted || fingerprint(&before) != fingerprint(&after) {
                return Err("Компоновка дисплеев изменилась".to_owned());
            }
            save(&after)?;
            confirmed = true;
        }
        Ok(())
    })();

    if !confirmed {
        let _ = rollback(&before, name);
    }
    outcome
}

fn main() -> ExitCode {
    let args: Vec<String> = match env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect()
    {
        Ok(args) => args,
        Err(_) => return ExitCode::from(2),
    };
    let result = match args.as_slice() {
        [cmd] if cmd == "list" => outputs().and_then(|d| list_outputs(&d)),
        [cmd] if cmd == "restore" => restore(false),
        [cmd, flag] if cmd == "restore" && flag == "--wait" => restore(true),
        [cmd] if cmd == "save" => {
            if env::var_os("PLUME_NESTED").as_deref() == Some("1".as_ref()) {
                Ok(())
            } else {
                outputs().and_then(|d| save(&d))
            }
        }
        [cmd, name, option, value] if cmd == "try" => preview(name, option, value),
        _ => return ExitCode::from(2),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("plume-displays: {err}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_dev(name: &str, make: &str, model: &str, serial: &str, x: i64, y: i64, refresh: f64) -> Value {
        Value::obj(vec![
            ("name", Value::Str(name.to_owned())),
            ("make", Value::Str(make.to_owned())),
            ("model", Value::Str(model.to_owned())),
            ("serial", Value::Str(serial.to_owned())),
            ("enabled", Value::Bool(true)),
            ("scale", Value::Float(1.0)),
            ("position", Value::obj(vec![("x", Value::Int(x)), ("y", Value::Int(y))])),
            ("transform", Value::Str("normal".to_owned())),
            (
                "modes",
                Value::Array(vec![Value::obj(vec![
                    ("width", Value::Int(1920)),
                    ("height", Value::Int(1080)),
                    ("refresh", Value::Float(refresh)),
                    ("current", Value::Bool(true)),
                ])]),
            ),
        ])
    }

    #[test]
    fn remaps_connectors_by_unique_identity_and_tolerates_refresh_drift() {
        let mut saved_devices = BTreeMap::new();
        saved_devices.insert("DP-1".to_owned(), sample_dev("DP-1", "Dell", "U2419", "AAA", 0, 0, 60.0));
        saved_devices.insert("DP-2".to_owned(), sample_dev("DP-2", "LG", "27GL", "BBB", 1920, 0, 144.0));
        let fp = fingerprint(&saved_devices);
        let prof = snapshot(&saved_devices).unwrap();
        let ids = identity_map(&saved_devices).unwrap();
        let profiles = Value::obj(vec![
            (fp.as_str(), prof),
            ("_meta", Value::obj(vec![(fp.as_str(), ids)])),
        ]);

        // Swap DP-1 and DP-2 and drift refresh slightly.
        let mut rebooted = BTreeMap::new();
        rebooted.insert("DP-2".to_owned(), sample_dev("DP-2", "Dell", "U2419", "AAA", 1920, 0, 59.95));
        rebooted.insert("DP-1".to_owned(), sample_dev("DP-1", "LG", "27GL", "BBB", 0, 0, 143.85));

        let matched = find_matching_profile(&profiles, &rebooted).expect("should match swapped connectors");
        let args = layout_args(&matched, &rebooted).unwrap();
        assert!(args.windows(2).any(|w| w == ["--pos", "1920,0"]));
        assert!(args.windows(2).any(|w| w == ["--pos", "0,0"]));

        // Different serial must NOT match.
        let mut other = BTreeMap::new();
        other.insert("DP-2".to_owned(), sample_dev("DP-2", "Dell", "U2419", "CCC", 1920, 0, 60.0));
        other.insert("DP-1".to_owned(), sample_dev("DP-1", "LG", "27GL", "BBB", 0, 0, 144.0));
        assert!(find_matching_profile(&profiles, &other).is_none());

        // Refresh drift of 0.1Hz matches closest mode; huge mismatch still restores position/scale.
        let mut huge = BTreeMap::new();
        huge.insert("DP-1".to_owned(), sample_dev("DP-1", "Dell", "U2419", "AAA", 100, 0, 120.0));
        let prof_single = Value::obj(vec![(
            "DP-1",
            Value::obj(vec![
                ("mode", Value::Array(vec![Value::Int(1920), Value::Int(1080), Value::Int(60000)])),
                ("scale", Value::Float(1.25)),
                ("position", Value::Array(vec![Value::Int(0), Value::Int(0)])),
                ("transform", Value::Str("normal".to_owned())),
            ]),
        )]);
        let args_huge = layout_args(&prof_single, &huge).unwrap();
        assert!(args_huge.windows(2).any(|w| w == ["--scale", "1.25"]));
        assert!(args_huge.windows(2).any(|w| w == ["--pos", "0,0"]));
        assert!(!args_huge.iter().any(|a| a == "--mode"));
    }

    #[test]
    fn snapshot_accepts_float_positions() {
        let mut devs = BTreeMap::new();
        let mut d = sample_dev("DP-1", "Dell", "U2419", "AAA", 0, 0, 60.0);
        d.insert("position", Value::obj(vec![("x", Value::Float(1920.2)), ("y", Value::Float(-0.4))]));
        devs.insert("DP-1".to_owned(), d);
        let snap = snapshot(&devs).unwrap();
        assert_eq!(
            snap.get("DP-1").and_then(|o| o.get("position")).and_then(Value::as_array),
            Some([Value::Int(1920), Value::Int(0)].as_slice())
        );
    }
}
