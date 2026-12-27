#![forbid(unsafe_code)]

mod graph;
mod stats;
mod table;

use gtk::{gio, glib, prelude::*};
use plume::label;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_millis(1500);

fn decimal(value: f64) -> String {
    format!("{value:.1}").replace('.', ",")
}

struct Monitor {
    summary: graph::Summary,
    table: table::Table,
    task: Cell<Option<glib::JoinHandle<()>>>,
}

impl Monitor {
    fn resume(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let task = glib::spawn_future_local(async move {
            // Starting with fresh counters excludes time spent paused. A single
            // worker owns the counters and completes before the next sample.
            let mut sampler = stats::Sampler::default();
            loop {
                let start = Instant::now();
                let Ok((next, sample)) = gio::spawn_blocking(move || {
                    let sample = sampler.sample();
                    (sampler, sample)
                })
                .await
                else {
                    break;
                };
                sampler = next;
                let Some(monitor) = weak.upgrade() else { break };
                if let Some(sample) = sample {
                    monitor.summary.update(&sample);
                    if let Some(processes) = sample.processes {
                        monitor.table.replace(processes);
                    }
                }
                drop(monitor);
                glib::timeout_future(INTERVAL.saturating_sub(start.elapsed())).await;
            }
        });
        self.task.set(Some(task));
    }

    fn stop(&self) -> bool {
        if let Some(task) = self.task.take() {
            task.abort();
            true
        } else {
            false
        }
    }
}

fn set_pause_icon(button: &gtk::Button, paused: bool) {
    let (icon, description) = if paused {
        ("media-playback-start-symbolic", "Продолжить обновление")
    } else {
        ("media-playback-pause-symbolic", "Приостановить обновление")
    };
    button.set_icon_name(icon);
    button.set_tooltip_text(Some(description));
    button.update_property(&[gtk::accessible::Property::Label(description)]);
}

fn build(app: &gtk::Application) {
    let window = plume::app_window(app);
    window.set_title(Some("Системный монитор — Plume"));
    window.add_css_class("pm-win");
    window.set_default_size(820, 600);
    let bar = plume::header_bar();
    let title = label("Системный монитор", "title");
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    bar.set_title_widget(Some(&title));
    let pause = gtk::Button::new();
    pause.add_css_class("plume-icon");
    set_pause_icon(&pause, false);
    bar.pack_start(&pause);
    window.set_titlebar(Some(&bar));

    let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
    root.set_margin_top(16);
    root.set_margin_bottom(16);
    root.set_margin_start(16);
    root.set_margin_end(16);
    window.set_child(Some(&root));
    let monitor = Rc::new(Monitor {
        summary: graph::Summary::new(&root),
        table: table::Table::new(&root, &window),
        task: Cell::default(),
    });
    monitor.resume();
    let controls = monitor.clone();
    pause.connect_clicked(move |button| {
        let paused = controls.stop();
        if !paused {
            controls.resume();
        }
        controls.summary.pause(paused);
        set_pause_icon(button, paused);
    });
    let state = monitor.clone();
    app.connect_shutdown(move |_| {
        state.stop();
    });
    app.connect_activate(glib::clone!(
        #[weak]
        window,
        move |_| window.present()
    ));
    app.connect_command_line(move |app, command| {
        app.activate();
        if command.options_dict().contains("memory") {
            monitor.table.sort_by_memory();
        }
        glib::ExitCode::SUCCESS
    });
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::new(
        Some("org.ouvert.plume.monitor"),
        gio::ApplicationFlags::HANDLES_COMMAND_LINE,
    );
    app.add_main_option(
        "memory",
        0.into(),
        glib::OptionFlags::empty(),
        glib::OptionArg::None,
        "Показать процессы по убыванию расхода памяти",
        None,
    );
    app.connect_startup(build);
    app.run()
}
