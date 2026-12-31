use super::SettingsApp;
use gtk::{Align, Orientation, pango, prelude::*};
use std::{ffi::CString, process::Command, time::Duration};

pub fn show_error(app: &SettingsApp, message: &str) {
    if let Some(win) = app.window.borrow().as_ref() {
        gtk::AlertDialog::builder()
            .message(message)
            .build()
            .show(Some(win));
    }
}

pub fn clear_box(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn settings_page() -> (gtk::ScrolledWindow, gtk::Box) {
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    let content = gtk::Box::new(Orientation::Vertical, 16);
    content.add_css_class("ps-page");
    scroll.set_child(Some(&content));
    (scroll, content)
}

pub fn make_section_title(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.add_css_class("ps-title");
    label.set_wrap(true);
    label.set_xalign(0.0);
    label
}

pub fn make_page_header(title_text: &str, subtitle_text: &str) -> gtk::Box {
    let container = gtk::Box::new(Orientation::Vertical, 4);
    container.append(&make_section_title(title_text));
    if !subtitle_text.is_empty() {
        let sub = gtk::Label::new(Some(subtitle_text));
        sub.add_css_class("ps-muted");
        sub.set_xalign(0.0);
        sub.set_wrap(true);
        sub.set_wrap_mode(pango::WrapMode::WordChar);
        sub.set_max_width_chars(78);
        container.append(&sub);
    }
    container
}

pub fn make_field_header(title_text: &str, hint_text: Option<&str>) -> gtk::Box {
    let container = gtk::Box::new(Orientation::Vertical, 2);
    let title = gtk::Label::new(Some(title_text));
    title.add_css_class("ps-card-title");
    title.set_xalign(0.0);
    container.append(&title);
    if let Some(hint_text) = hint_text
        && !hint_text.is_empty()
    {
        let hint = gtk::Label::new(Some(hint_text));
        hint.add_css_class("ps-muted");
        hint.set_xalign(0.0);
        hint.set_wrap(true);
        hint.set_wrap_mode(pango::WrapMode::WordChar);
        container.append(&hint);
    }
    container
}

pub fn make_info_row(key: &str, val: &str) -> gtk::Box {
    let row = gtk::Box::new(Orientation::Horizontal, 12);
    let k = gtk::Label::new(Some(key));
    k.add_css_class("ps-muted");
    k.set_xalign(0.0);
    k.set_wrap(true);
    k.set_max_width_chars(26);
    k.set_size_request(176, -1);

    let v = gtk::Label::new(Some(val));
    v.set_xalign(0.0);
    v.set_wrap(true);
    v.set_wrap_mode(pango::WrapMode::WordChar);
    v.set_selectable(true);

    row.append(&k);
    row.append(&v);
    row
}

pub fn setting_row(parent: &gtk::Box, label: &str, control: &impl IsA<gtk::Widget>) -> gtk::Box {
    let row = gtk::Box::new(Orientation::Horizontal, 12);
    row.add_css_class("ps-row");
    let name = plume::label(label, "ps-row-label");
    name.set_hexpand(true);
    name.set_wrap(true);
    name.set_mnemonic_widget(Some(control));
    control.set_valign(Align::Center);
    row.append(&name);
    row.append(control);
    parent.append(&row);
    row
}

pub fn setting_with_hint(
    title_text: &str,
    description: &str,
    toggle: &impl IsA<gtk::Widget>,
) -> gtk::Box {
    let row = gtk::Box::new(Orientation::Horizontal, 12);
    let text = gtk::Box::new(Orientation::Vertical, 2);
    text.set_hexpand(true);
    let title = plume::label(title_text, "ps-row-label");
    title.set_wrap(true);
    title.set_mnemonic_widget(Some(toggle));
    let details = gtk::Label::new(Some(description));
    details.add_css_class("ps-muted");
    details.set_xalign(0.0);
    details.set_wrap(true);
    toggle.set_valign(Align::Center);
    text.append(&title);
    text.append(&details);
    row.append(&text);
    row.append(toggle);
    row
}

pub fn wall_preview(picture: &gtk::Picture, width: i32, height: i32) -> gtk::Overlay {
    let frame = gtk::Overlay::new();
    frame.add_css_class("ps-preview-wrap");
    frame.set_overflow(gtk::Overflow::Hidden);
    frame.set_size_request(width, height);
    frame.set_child(Some(&gtk::Box::new(Orientation::Vertical, 0)));
    picture.set_content_fit(gtk::ContentFit::Cover);
    frame.add_overlay(picture);
    frame
}

pub fn shortcut_label(keys: &str) -> gtk::Label {
    let label = plume::label(keys, "ps-keycap");
    label.set_valign(Align::Center);
    label.set_wrap(true);
    label.set_selectable(true);
    label
}

pub fn set_choice(button: &gtk::Button, selected: bool) {
    if selected {
        button.add_css_class("ps-choice");
    } else {
        button.remove_css_class("ps-choice");
    }
    button.update_state(&[gtk::accessible::State::Pressed(if selected {
        gtk::AccessibleTristate::True
    } else {
        gtk::AccessibleTristate::False
    })]);
}

pub fn find_program(name: &str) -> Option<std::path::PathBuf> {
    gtk::glib::find_program_in_path(name)
}

pub fn launch_tool(button: &gtk::Button, cmd: &str, arg: Option<&str>) {
    let Ok(c_cmd) = CString::new(cmd) else {
        return;
    };
    let c_arg = arg.and_then(|a| CString::new(a).ok());
    if !plume::start(&c_cmd, c_arg.as_deref()) {
        let dialog = gtk::AlertDialog::builder()
            .message(format!("Не удалось открыть {cmd}"))
            .build();
        let parent = button.root().and_downcast::<gtk::Window>();
        dialog.show(parent.as_ref());
    }
}

pub fn device_page(
    title: &str,
    subtitle: &str,
    content: &gtk::Widget,
    label: &str,
    tool: &'static str,
) -> gtk::ScrolledWindow {
    let (scroll, content_box) = settings_page();
    content_box.append(&make_page_header(title, subtitle));
    content_box.append(content);

    let button = gtk::Button::with_label(label);
    button.add_css_class("ps-btn");
    button.set_halign(Align::Start);
    let available = find_program(tool).is_some();
    button.set_sensitive(available);
    if !available {
        button.set_tooltip_text(Some(&format!("Нужна программа {tool}")));
    }
    button.connect_clicked(move |btn| launch_tool(btn, tool, None));
    content_box.append(&button);
    scroll
}

pub fn run_command_capture(argv: &[&str]) -> String {
    let Some((prog, args)) = argv.split_first() else {
        return String::new();
    };
    let mut cmd = Command::new(prog);
    cmd.args(args);
    plume::runtime::run_command_timeout(&mut cmd, Duration::from_secs(10), false)
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default()
}

pub fn run_command_success(argv: &[&str]) -> bool {
    let Some((prog, args)) = argv.split_first() else {
        return false;
    };
    let mut cmd = Command::new(prog);
    cmd.args(args);
    plume::runtime::run_command_timeout(&mut cmd, Duration::from_secs(10), false)
        .is_ok_and(|out| out.status.success())
}

pub fn run_command_background(argv: &[&str]) -> bool {
    let os_args: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
    if os_args.is_empty() {
        return false;
    }
    gtk::gio::Subprocess::newv(
        &os_args,
        gtk::gio::SubprocessFlags::STDOUT_SILENCE | gtk::gio::SubprocessFlags::STDERR_SILENCE,
    )
    .is_ok()
}

pub fn format_units_scale(scale: &gtk::Scale, unit: &'static str) {
    scale.set_draw_value(true);
    scale.set_value_pos(gtk::PositionType::Right);
    scale.set_format_value_func(move |_, value| format!("{value:.0}{unit}"));
}
