use super::{INTERVAL, label, stats::Snapshot};
use gtk::{cairo, gdk, prelude::*};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

const HISTORY: Duration = Duration::from_secs(90);
const MAX_POINTS: usize = (HISTORY.as_millis() / INTERVAL.as_millis()) as usize + 1;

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
            let x = 4.0 + f64::from(width - 8) * (1.0 - age / HISTORY.as_secs_f64());
            let y = 4.0 + f64::from(height - 8) * (1.0 - percent.clamp(0.0, 100.0) / 100.0);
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
        let disk = column(&row, "Диск /", None);
        card.append(&row);

        let graph = gtk::DrawingArea::new();
        graph.add_css_class("pm-graph");
        graph.set_size_request(-1, 84);
        card.append(&graph);
        let labels = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let span = label(&format!("{} с назад", HISTORY.as_secs()), "pm-muted");
        span.set_hexpand(true);
        labels.append(&span);
        let axis = label("Сейчас", "pm-muted");
        labels.append(&axis);
        card.append(&labels);
        root.append(&card);

        let history = Rc::new(RefCell::new(History::default()));
        let points = history.clone();
        let time_label = axis.clone();
        graph.set_draw_func(move |area, cr, w, h| {
            let mut grid = time_label.color();
            grid.set_alpha(0.18);
            cr.set_source_color(&grid);
            cr.set_line_width(1.0);
            for i in 1..4 {
                let y = f64::from(4 + (h - 8) * i / 4) + 0.5;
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
        self.axis.set_text(if paused { "Пауза" } else { "Сейчас" });
    }

    pub fn update(&self, snapshot: &Snapshot) {
        self.cpu.set_text(
            &snapshot
                .cpu
                .map_or_else(|| "…".into(), |v| format!("{v:.1} %")),
        );
        self.ram.set_text(&snapshot.ram.as_ref().map_or_else(
            || "—".into(),
            |r| {
                format!(
                    "{:.1} из {:.1} ГиБ · {:.0} %",
                    r.used_gib,
                    r.total_gib,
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
