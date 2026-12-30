use super::{INTERVAL, decimal, label, stats::Snapshot};
use gtk::{cairo, gdk, prelude::*};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

const HISTORY: Duration = Duration::from_secs(90);
const MAX_POINTS: usize = (HISTORY.as_millis() / INTERVAL.as_millis()) as usize + 1;

// Leave room for the endpoint marker and align with the centres of the scale labels.
fn graph_y(height: i32, percent: f64) -> f64 {
    let span = f64::from((height - 16).max(0));
    8.0 + span * (1.0 - percent.clamp(0.0, 100.0) / 100.0)
}

struct Point {
    time: Instant,
    cpu: Option<f64>,
    ram: Option<f64>,
}

#[derive(Default)]
struct History(VecDeque<Point>);

impl History {
    fn push(&mut self, point: Point) {
        while self.0.len() >= MAX_POINTS
            || self
                .0
                .front()
                .is_some_and(|p| point.time.duration_since(p.time) > HISTORY)
        {
            self.0.pop_front();
        }
        self.0.push_back(point);
    }

    fn draw(
        &self,
        cr: &cairo::Context,
        size: (i32, i32),
        color: gdk::RGBA,
        dashed: bool,
        value: fn(&Point) -> Option<f64>,
    ) -> Result<(), cairo::Error> {
        let Some(last) = self.0.back() else {
            return Ok(());
        };
        let (width, height) = size;
        cr.save()?;
        cr.set_source_color(&color);
        cr.set_line_width(2.0);
        cr.set_line_join(cairo::LineJoin::Round);
        if dashed {
            cr.set_dash(&[5.0, 4.0], 0.0);
        }
        let mut previous = None;
        for point in &self.0 {
            let Some(percent) = value(point) else {
                previous = None;
                continue;
            };
            let age = last.time.duration_since(point.time).as_secs_f64();
            let x = 4.0 + f64::from((width - 8).max(0)) * (1.0 - age / HISTORY.as_secs_f64());
            let y = graph_y(height, percent);
            // Do not interpolate across a pause or a missed series of samples.
            if previous.is_some_and(|t| point.time.duration_since(t) <= INTERVAL * 3) {
                cr.line_to(x, y);
            } else {
                cr.move_to(x, y);
            }
            previous = Some(point.time);
        }
        if previous == Some(last.time) {
            let (x, y) = cr.current_point()?;
            cr.stroke()?;
            cr.arc(x, y, 3.0, 0.0, std::f64::consts::TAU);
            cr.fill()?;
        } else {
            cr.stroke()?;
        }
        cr.restore()
    }
}

pub struct Summary {
    cpu: gtk::Label,
    ram: gtk::Label,
    disk: gtk::Label,
    axis: gtk::Label,
    graph: gtk::DrawingArea,
    history: Rc<RefCell<History>>,
}

fn column(row: &gtk::Box, name: &str, key: Option<&gtk::Box>) -> gtk::Label {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.set_hexpand(true);
    let heading = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    if let Some(key) = key {
        key.set_valign(gtk::Align::Center);
        heading.append(key);
    }
    heading.append(&label(name, "pm-muted"));
    column.append(&heading);
    let value = label("…", "pm-value");
    value.set_ellipsize(gtk::pango::EllipsizeMode::End);
    column.append(&value);
    row.append(&column);
    value
}

impl Summary {
    pub fn new(root: &gtk::Box) -> Self {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
        card.add_css_class("pm-card");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        let cpu_key = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let ram_key = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        cpu_key.add_css_class("pm-cpu-key");
        ram_key.add_css_class("pm-ram-key");
        let cpu = column(&row, "Процессор", Some(&cpu_key));
        let ram = column(&row, "Память", Some(&ram_key));
        let disk = column(&row, "Корневой раздел /", None);
        card.append(&row);

        let graph = gtk::DrawingArea::new();
        graph.add_css_class("pm-graph");
        graph.set_size_request(-1, 84);
        graph.set_hexpand(true);
        let chart = gtk::Grid::new();
        chart.set_column_spacing(8);
        chart.set_row_spacing(8);
        let scale = gtk::CenterBox::new();
        scale.set_orientation(gtk::Orientation::Vertical);
        let tick = |value: &str| {
            let tick = label(value, "pm-muted");
            tick.set_xalign(1.0);
            tick
        };
        scale.set_start_widget(Some(&tick("100 %")));
        scale.set_center_widget(Some(&tick("50 %")));
        scale.set_end_widget(Some(&tick("0 %")));
        chart.attach(&scale, 0, 0, 1, 1);
        chart.attach(&graph, 1, 0, 1, 1);

        let labels = gtk::CenterBox::new();
        let span = label(&format!("{} с назад", HISTORY.as_secs()), "pm-muted");
        let axis = label("Сейчас", "pm-muted");
        labels.set_start_widget(Some(&span));
        labels.set_end_widget(Some(&axis));
        chart.attach(&labels, 1, 1, 1, 1);
        card.append(&chart);
        root.append(&card);

        let history = Rc::new(RefCell::new(History::default()));
        let points = history.clone();
        let time_label = axis.clone();
        graph.set_draw_func(move |area, cr, w, h| {
            let mut grid = time_label.color();
            grid.set_alpha(0.18);
            cr.set_source_color(&grid);
            cr.set_line_width(1.0);
            for percent in [0.0, 25.0, 50.0, 75.0, 100.0] {
                let y = graph_y(h, percent).floor() + 0.5;
                cr.move_to(0.0, y);
                cr.line_to(f64::from(w), y);
            }
            let history = points.borrow();
            let result = cr
                .stroke()
                .and_then(|_| history.draw(cr, (w, h), area.color(), false, |p| p.cpu))
                .and_then(|_| history.draw(cr, (w, h), ram_key.color(), true, |p| p.ram));
            if let Err(error) = result {
                eprintln!("Не удалось отрисовать график: {error}");
            }
        });
        Self {
            cpu,
            ram,
            disk,
            graph,
            axis,
            history,
        }
    }

    pub fn pause(&self, paused: bool) {
        if paused {
            let time = gtk::glib::DateTime::now_local().and_then(|now| now.format("%H:%M:%S"));
            self.axis.set_text(&time.map_or_else(
                |_| "Пауза".to_owned(),
                |stamp| format!("Пауза · {stamp}"),
            ));
        } else {
            self.axis.set_text("Сейчас");
        }
    }

    pub fn update(&self, snapshot: &Snapshot) {
        self.cpu.set_text(
            &snapshot
                .cpu
                .map_or_else(|| "…".into(), |v| format!("{} %", decimal(v))),
        );
        self.ram.set_text(&snapshot.ram.as_ref().map_or_else(
            || "—".into(),
            |r| {
                format!(
                    "{} из {} ГиБ · {:.0} %",
                    decimal(r.used_gib),
                    decimal(r.total_gib),
                    r.percent()
                )
            },
        ));
        self.disk.set_text(&snapshot.disk.as_ref().map_or_else(
            || "—".into(),
            |d| format!("{:.0} из {:.0} ГиБ", d.used_gib, d.total_gib),
        ));
        self.history.borrow_mut().push(Point {
            time: snapshot.time,
            cpu: snapshot.cpu,
            ram: snapshot.ram.as_ref().map(|m| m.percent()),
        });
        self.graph.queue_draw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_scale_matches_ticks_and_clamps_outliers() {
        for (percent, expected) in [(-5.0, 76.0), (0.0, 76.0), (50.0, 42.0), (100.0, 8.0), (110.0, 8.0)] {
            assert_eq!(graph_y(84, percent), expected);
        }
    }

    #[test]
    fn readings_use_one_decimal_place_and_a_comma() {
        assert_eq!(decimal(0.0), "0,0");
        assert_eq!(decimal(3.76), "3,8");
        assert_eq!(decimal(104.16), "104,2");
    }

    #[test]
    fn history_limits_samples_and_expires_old_points() {
        let start = Instant::now();
        let mut history = History::default();
        let point = |time| Point {
            time,
            cpu: Some(23.0),
            ram: None,
        };
        for n in 0..=90 {
            history.push(point(start + Duration::from_secs(n)));
        }
        assert_eq!(history.0.len(), MAX_POINTS);
        history.push(point(start + 2 * HISTORY));
        assert_eq!(history.0.len(), 2);
        history.push(point(start + 4 * HISTORY));
        assert_eq!(history.0.len(), 1);
    }
}
