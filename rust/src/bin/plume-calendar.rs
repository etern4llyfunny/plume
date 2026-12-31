#![forbid(unsafe_code)]

use gtk::{Orientation, gdk, gio, glib, prelude::*};
use plume::label;
use std::{cell::Cell, ffi::OsStr};

const TWO_COLUMN_WIDTH: i32 = 800;

fn clock_text(now: &glib::DateTime) -> Result<(glib::GString, glib::GString), glib::BoolError> {
    Ok((now.format("%H:%M")?, now.format("%A, %-d %B")?))
}

fn analog_clock_widget() -> (gtk::DrawingArea, gtk::Box) {
    let dial = gtk::DrawingArea::new();
    dial.set_content_width(116);
    dial.set_content_height(116);
    dial.set_halign(gtk::Align::Center);
    dial.set_valign(gtk::Align::Center);

    dial.set_draw_func(|_, cr, w, h| {
        let style = plume::theme_style();
        let mode = plume::theme_mode();
        let tint = plume::theme_tint();
        let spec = plume::style::style_spec(&style);
        let fallback_accent = if mode == "light" {
            spec.accent_light
        } else {
            spec.accent_dark
        };
        let raw_accent = plume::pref(c"theme.ini", c"accent", c"");
        let accent = if plume::valid_color(&raw_accent) {
            raw_accent
        } else {
            fallback_accent.to_owned()
        };
        let seed = plume::wallpaper_seed();
        let p = plume::style::build_style_palette(
            &plume::root_dir(),
            &style,
            &mode,
            &accent,
            &tint,
            seed.as_deref(),
        );
        let get = |k: &str, fb: &str| p.get(k).cloned().unwrap_or_else(|| fb.to_owned());
        let Ok(now) = glib::DateTime::now_local() else {
            return;
        };
        let hr = f64::from(now.hour());
        let min = f64::from(now.minute());
        let sec = f64::from(now.second());
        let day_short = now.format("%a %-d").map(|s| s.to_string()).unwrap_or_default();

        if style == "material-you" {
            plume::shapes::draw_m3_clock(
                cr,
                w,
                h,
                hr,
                min,
                sec,
                &get("container", "#4f378b"),
                &get("accent", "#d0bcff"),
                &get("on_container", "#eaddff"),
                &day_short,
            );
        } else if style == "nothing" {
            plume::shapes::draw_nothing_clock(
                cr,
                w,
                h,
                hr,
                min,
                sec,
                &get("card", "#111111"),
                &get("fg", "#ffffff"),
                &get("muted", "#9a9a9e"),
                &get("border", "#2c2c2e"),
                &get("signal", "#d71921"),
            );
        }
    });

    let holder = gtk::Box::new(Orientation::Vertical, 0);
    holder.append(&dial);
    holder.set_visible(matches!(plume::theme_style().as_str(), "material-you" | "nothing"));
    (dial, holder)
}

fn clock() -> gtk::Box {
    let clock = gtk::Box::new(Orientation::Vertical, 0);
    clock.set_hexpand(true);
    let time = label("", "cal-time");
    let date = label("", "cal-muted");
    clock.append(&time);
    clock.append(&date);

    let update = move || {
        if let Ok((hour, day)) = glib::DateTime::now_local().and_then(|now| clock_text(&now)) {
            time.set_text(&hour);
            date.set_text(&day);
        }
    };
    update();
    let timer = Cell::new(Some(glib::timeout_add_seconds_local(1, move || {
        update();
        glib::ControlFlow::Continue
    })));
    clock.connect_destroy(move |_| {
        if let Some(id) = timer.take() {
            id.remove();
        }
    });
    clock
}

fn date_panel() -> gtk::Box {
    let panel = gtk::Box::new(Orientation::Vertical, 12);
    let heading = gtk::Box::new(Orientation::Horizontal, 12);
    let (dial, dial_box) = analog_clock_widget();
    heading.append(&dial_box);
    let text_col = clock();
    text_col.set_valign(gtk::Align::Center);
    heading.append(&text_col);
    let today = gtk::Button::with_label("Сегодня");
    today.set_valign(gtk::Align::Center);
    heading.append(&today);
    panel.append(&heading);

    let dial_tick = dial.downgrade();
    let timer = Cell::new(Some(glib::timeout_add_seconds_local(1, move || {
        if let Some(d) = dial_tick.upgrade()
            && d.is_visible()
        {
            d.queue_draw();
        }
        glib::ControlFlow::Continue
    })));
    let dial_box_w = dial_box.downgrade();
    let dial_w = dial.downgrade();
    plume::watch(&panel, "theme.ini", move || {
        let style = plume::theme_style();
        let show = matches!(style.as_str(), "material-you" | "nothing");
        if let Some(b) = dial_box_w.upgrade() {
            b.set_visible(show);
        }
        if let Some(d) = dial_w.upgrade() {
            d.queue_draw();
        }
    });
    panel.connect_destroy(move |_| {
        if let Some(id) = timer.take() {
            id.remove();
        }
    });

    let section = gtk::Box::new(Orientation::Vertical, 4);
    section.add_css_class("cal-section");
    let calendar = gtk::Calendar::new();
    section.append(&calendar);
    panel.append(&section);
    today.connect_clicked(move |_| {
        if let Ok(now) = glib::DateTime::now_local() {
            calendar.select_day(&now);
        }
    });
    panel
}

fn notification_controls(window: &gtk::ApplicationWindow) -> gtk::Box {
    let controls = gtk::Box::new(Orientation::Horizontal, 12);
    controls.add_css_class("plume-section");
    let text = gtk::Box::new(Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&label("Не беспокоить", "plume-title"));
    let status = label("Проверка…", "plume-muted");
    text.append(&status);
    controls.append(&text);
    controls.append(&plume::quiet_switch(&status));

    let settings = plume::icon_button(c"preferences-system-symbolic", c"Настройки уведомлений");
    settings.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| {
            let argv = [
                OsStr::new("plume-settings"),
                OsStr::new("--page=notifications"),
            ];
            match gio::Subprocess::newv(&argv, gio::SubprocessFlags::NONE) {
                Ok(_) => window.close(),
                Err(error) => eprintln!("Не удалось запустить plume-settings: {error}"),
            }
        }
    ));
    controls.append(&settings);
    controls
}

fn activate(app: &gtk::Application) {
    if let Some(previous) = app.windows().first() {
        previous.close();
        return;
    }

    let card = gtk::Box::new(Orientation::Vertical, 12);
    let window = plume::popup(app, &card, c"plume-calendar", plume::PopupAnchor::Clock);
    let date = date_panel();
    let notices = plume::notification_list();
    let controls = notification_controls(&window);

    let focused_width = plume::runtime::call("window-rules/get-focused-output", None)
        .ok()
        .and_then(|reply| {
            reply
                .get("info")
                .and_then(|i| i.get("geometry"))
                .and_then(|g| g.get("width"))
                .and_then(plume::json::Value::as_f64)
                .map(|w| w.round() as i32)
        })
        .filter(|&w| w > 0);
    let width = focused_width.unwrap_or_else(|| {
        WidgetExt::display(&window)
            .monitors()
            .item(0)
            .and_downcast::<gdk::Monitor>()
            .map_or(0, |monitor| monitor.geometry().width())
    });
    if width < TWO_COLUMN_WIDTH {
        let stack = gtk::Stack::new();
        stack.add_titled(&date, Some("date"), "Календарь");
        stack.add_titled(&notices, Some("notices"), "Уведомления");
        let tabs = gtk::StackSwitcher::new();
        tabs.set_stack(Some(&stack));
        tabs.set_halign(gtk::Align::Center);
        card.append(&tabs);
        card.append(&stack);
        card.append(&controls);
    } else {
        let row = gtk::Box::new(Orientation::Horizontal, 16);
        date.append(&controls);
        row.append(&date);
        row.append(&gtk::Separator::new(Orientation::Vertical));
        row.append(&notices);
        card.append(&row);
    }
    window.set_visible(true);
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(Some("org.plume.Calendar"), gio::ApplicationFlags::empty());
    app.connect_activate(activate);
    app.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_rolls_over_at_midnight() {
        let before = glib::DateTime::from_utc(2024, 12, 31, 23, 59, 59.0).unwrap();
        let after = before.add_seconds(1.0).unwrap();
        let (last_minute, last_day) = clock_text(&before).unwrap();
        let (first_minute, first_day) = clock_text(&after).unwrap();
        assert_eq!(last_minute, "23:59");
        assert_eq!(first_minute, "00:00");
        assert_ne!(last_day, first_day);
        assert!(last_day.split_whitespace().any(|word| word == "31"));
        assert!(first_day.contains(", 1 "));
    }
}
