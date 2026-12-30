use super::{decimal, label, stats::Process};
use gtk::{gio, glib, prelude::*};
use std::cell::{OnceCell, Ref, RefCell};
use std::rc::Rc;

struct Row {
    process: Process,
    search: String,
    sort_name: OnceCell<glib::CollationKey>,
}

impl Row {
    fn new(process: Process) -> Self {
        let search = format!("{} {}", glib::casefold(&process.name), process.pid);
        Self {
            process,
            search,
            sort_name: OnceCell::new(),
        }
    }

    fn sort_name(&self) -> &glib::CollationKey {
        self.sort_name
            .get_or_init(|| glib::CollationKey::from(&self.process.name))
    }

    fn matches(&self, query: &str) -> bool {
        self.search.contains(query)
    }
}

fn row(item: &glib::Object) -> Ref<'_, Row> {
    item.downcast_ref::<glib::BoxedAnyObject>()
        .expect("process model item")
        .borrow()
}

#[derive(Clone, Copy)]
enum Column {
    Name,
    Pid,
    Cpu,
    Memory,
}

impl Column {
    fn compare(self, a: &Row, b: &Row) -> gtk::Ordering {
        let (left, right) = (&a.process, &b.process);
        let order = match self {
            Self::Name => a.sort_name().cmp(b.sort_name()),
            Self::Pid => left.pid.cmp(&right.pid),
            Self::Cpu => left.cpu.total_cmp(&right.cpu),
            Self::Memory => left.mib.total_cmp(&right.mib),
        };
        order.then_with(|| left.pid.cmp(&right.pid)).into()
    }

    fn append(self, view: &gtk::ColumnView, title: &str) -> gtk::ColumnViewColumn {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(move |_, item| {
            let cell = gtk::Label::new(None);
            cell.set_xalign(if matches!(self, Self::Name) { 0.0 } else { 1.0 });
            match self {
                Self::Name => cell.set_ellipsize(gtk::pango::EllipsizeMode::End),
                Self::Pid => cell.add_css_class("pm-muted"),
                _ => {}
            }
            item.downcast_ref::<gtk::ListItem>()
                .unwrap()
                .set_child(Some(&cell));
        });
        factory.connect_bind(move |_, item| {
            let item = item.downcast_ref::<gtk::ListItem>().unwrap();
            let Some(object) = item.item() else { return };
            let cell = item.child().and_downcast::<gtk::Label>().unwrap();
            let process = &row(&object).process;
            match self {
                Self::Name => cell.set_text(&process.name),
                Self::Pid => cell.set_text(&process.pid.to_string()),
                Self::Cpu => cell.set_text(&format!("{} %", decimal(process.cpu))),
                Self::Memory => cell.set_text(&format!("{} МиБ", decimal(process.mib))),
            }
        });
        let column = gtk::ColumnViewColumn::new(Some(title), Some(factory));
        match self {
            Self::Name => column.set_expand(true),
            Self::Pid | Self::Cpu => column.set_fixed_width(108),
            Self::Memory => column.set_fixed_width(136),
        }
        column.set_sorter(Some(&gtk::CustomSorter::new(move |a, b| {
            self.compare(&row(a), &row(b))
        })));
        view.append_column(&column);
        column
    }
}

fn show_error(window: &gtk::ApplicationWindow, error: std::io::Error) {
    gtk::AlertDialog::builder()
        .message("Не удалось завершить процесс")
        .detail(error.to_string())
        .build()
        .show(Some(window));
}

fn confirm_end(window: &gtk::ApplicationWindow, process: &Process) {
    let request = match process.prepare_end() {
        Ok(request) => request,
        Err(error) => return show_error(window, error),
    };
    let alert = gtk::AlertDialog::builder()
        .message(format!(
            "Завершить «{}» (PID {})?",
            process.name, process.pid
        ))
        .detail("Несохранённые данные приложения могут быть потеряны.")
        .buttons(["Отмена", "Завершить"])
        .cancel_button(0)
        .default_button(0)
        .build();
    let parent = window.downgrade();
    alert.choose(Some(window), gio::Cancellable::NONE, move |answer| {
        if let (Ok(1), Some(window)) = (answer, parent.upgrade())
            && window.is_visible()
            && let Err(error) = request.confirm()
        {
            show_error(&window, error);
        }
    });
}

pub struct Table {
    store: gio::ListStore,
    selection: gtk::SingleSelection,
    view: gtk::ColumnView,
    memory: gtk::ColumnViewColumn,
}

impl Table {
    pub fn new(root: &gtk::Box, window: &gtk::ApplicationWindow) -> Self {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let query = Rc::new(RefCell::new(glib::GString::default()));
        let text = query.clone();
        let filter = gtk::CustomFilter::new(move |item| {
            let text = text.borrow();
            text.is_empty() || row(item).matches(text.as_str())
        });
        let filtered = gtk::FilterListModel::new(Some(store.clone()), Some(filter.clone()));
        let sorted = gtk::SortListModel::new(Some(filtered), None::<gtk::Sorter>);
        let selection = gtk::SingleSelection::new(Some(sorted.clone()));
        selection.set_autoselect(false);
        selection.set_can_unselect(true);
        let view = gtk::ColumnView::new(Some(selection.clone()));
        view.add_css_class("pm-processes");
        Column::Name.append(&view, "Процесс");
        Column::Pid.append(&view, "PID");
        let cpu = Column::Cpu.append(&view, "ЦП");
        let memory = Column::Memory.append(&view, "Память");
        view.sort_by_column(Some(&cpu), gtk::SortType::Descending);
        sorted.set_sorter(view.sorter().as_ref());

        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let search = gtk::SearchEntry::new();
        search.add_css_class("pm-entry");
        search.set_placeholder_text(Some("Название процесса или PID"));
        search.set_hexpand(true);
        search.connect_changed(move |entry| {
            query.replace(glib::casefold(entry.text()));
            filter.changed(gtk::FilterChange::Different);
        });
        let table = view.clone();
        search.connect_stop_search(move |entry| {
            entry.set_text("");
            table.grab_focus();
        });
        actions.append(&search);

        let end = gtk::Button::with_label("Завершить…");
        end.add_css_class("pm-kill");
        end.set_sensitive(false);
        actions.append(&end);
        root.append(&actions);
        let parent = window.downgrade();
        let selected = selection.downgrade();
        end.connect_clicked(move |_| {
            if let Some(window) = parent.upgrade()
                && let Some(item) = selected.upgrade().and_then(|s| s.selected_item())
            {
                confirm_end(&window, &row(&item).process);
            }
        });
        selection.connect_selected_item_notify(move |s| {
            end.set_sensitive(
                s.selected_item()
                    .is_some_and(|item| row(&item).process.can_end),
            );
        });

        let scroll = gtk::ScrolledWindow::new();
        scroll.set_vexpand(true);
        scroll.set_child(Some(&view));
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&scroll));
        let empty = label("Процессов не найдено", "pm-muted");
        empty.set_halign(gtk::Align::Center);
        empty.set_valign(gtk::Align::Center);
        empty.set_visible(false);
        overlay.add_overlay(&empty);
        root.append(&overlay);
        selection.connect_items_changed(move |model, _, _, _| {
            empty.set_visible(model.n_items() == 0);
        });
        Self {
            store,
            selection,
            view,
            memory,
        }
    }

    pub fn sort_by_memory(&self) {
        self.view.sort_by_column(None, gtk::SortType::Descending);
        self.view
            .sort_by_column(Some(&self.memory), gtk::SortType::Descending);
        if self.selection.n_items() > 0 {
            self.view
                .scroll_to(0, None, gtk::ListScrollFlags::empty(), None);
        }
    }

    pub fn replace(&self, processes: Vec<Process>) {
        let selected = self
            .selection
            .selected_item()
            .map(|item| row(&item).process.identity());
        let rows: Vec<_> = processes
            .into_iter()
            .map(|process| glib::BoxedAnyObject::new(Row::new(process)))
            .collect();
        self.store.splice(0, self.store.n_items(), &rows);
        if let Some(identity) = selected {
            let position = (0..self.selection.n_items()).find(|&idx| {
                self.selection
                    .item(idx)
                    .is_some_and(|item| row(&item).process.identity() == identity)
            });
            self.selection
                .set_selected(position.unwrap_or(gtk::INVALID_LIST_POSITION));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(pid: i32, name: &str, cpu: f64, mib: f64) -> Row {
        let mut p = Process::default();
        p.pid = pid;
        p.name = name.to_owned();
        p.cpu = cpu;
        p.mib = mib;
        Row::new(p)
    }

    #[test]
    fn search_uses_unicode_casefold_and_pid() {
        let row = example(12034, "Тестовый Процесс", 0.0, 0.0);
        assert!(row.matches("процесс"));
        assert!(row.matches("12034"));
        assert!(!row.matches("другой"));
    }

    #[test]
    fn columns_order_by_value_and_use_pid_for_ties() {
        let first = example(2, "alpha", 10.0, 120.0);
        let second = example(10, "beta", 2.0, 90.0);
        let equal = example(3, "alpha", 10.0, 120.0);
        assert_eq!(
            Column::Name.compare(&first, &second),
            gtk::Ordering::Smaller
        );
        assert_eq!(Column::Pid.compare(&first, &second), gtk::Ordering::Smaller);
        assert_eq!(Column::Cpu.compare(&first, &second), gtk::Ordering::Larger);
        assert_eq!(
            Column::Memory.compare(&first, &second),
            gtk::Ordering::Larger
        );
        assert_eq!(Column::Cpu.compare(&first, &equal), gtk::Ordering::Smaller);
    }
}
