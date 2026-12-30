#![forbid(unsafe_code)]

use gtk::{Orientation, gdk, gio, glib, pango, prelude::*};
use plume::terminal::{self, Prefs};
use std::{
    cell::{Cell, RefCell},
    env,
    ffi::{CString, OsString},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
};

const HELP_TEXT: &str = "\
Использование: plume-terminal [ПАРАМЕТРЫ…] [-e КОМАНДА [АРГУМЕНТЫ…]]

Параметры:
  -d, --directory=ПУТЬ       Рабочая папка
  -t, --title=ТЕКСТ          Заголовок окна
      --hold                 Оставить вкладку после выполнения команды
      --preferences          Открыть настройки терминала
      --execute              Запустить команду с аргументами
  -h, --help                 Показать эту справку

После -e, --execute или -- передай программу и её аргументы.
Для запуска команды с относительными путями используется текущая папка.
";

#[derive(Debug, Eq, PartialEq)]
enum ParseResult {
    Help,
    Run(Cli),
}

#[derive(Debug, Eq, PartialEq)]
struct Cli {
    directory: Option<PathBuf>,
    title: Option<String>,
    command: Option<Vec<OsString>>,
    hold: bool,
    preferences: bool,
}

fn parse_value(
    args: &[OsString],
    index: &mut usize,
    inline: Option<&std::ffi::OsStr>,
    flag: &str,
) -> Result<OsString, String> {
    if let Some(value) = inline {
        return Ok(value.to_owned());
    }
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| format!("Отсутствует значение для {flag}."))
}

fn parse_args(args: Vec<OsString>) -> Result<ParseResult, String> {
    let mut directory: Option<PathBuf> = None;
    let mut title: Option<String> = None;
    let mut command: Option<Vec<OsString>> = None;
    let mut hold = false;
    let mut preferences = false;

    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let bytes = arg.as_bytes();
        if bytes == b"-e" || bytes == b"--execute" || bytes == b"--" {
            let rest = &args[index + 1..];
            if rest.is_empty() || rest[0].is_empty() {
                return Err(format!("Укажите команду после {}.", arg.to_string_lossy()));
            }
            command = Some(rest.to_vec());
            break;
        }
        if bytes == b"-h" || bytes == b"--help" {
            return Ok(ParseResult::Help);
        }
        if bytes == b"--hold" {
            hold = true;
        } else if bytes == b"--preferences" {
            preferences = true;
        } else if bytes == b"-d" || bytes == b"--directory" || bytes == b"--working-directory" {
            let value = parse_value(&args, &mut index, None, &arg.to_string_lossy())?;
            directory = Some(PathBuf::from(value));
        } else if let Some(rest) = bytes.strip_prefix(b"--directory=") {
            directory = Some(PathBuf::from(std::ffi::OsStr::from_bytes(rest)));
        } else if let Some(rest) = bytes.strip_prefix(b"--working-directory=") {
            directory = Some(PathBuf::from(std::ffi::OsStr::from_bytes(rest)));
        } else if let Some(rest) = bytes.strip_prefix(b"-d") {
            directory = Some(PathBuf::from(std::ffi::OsStr::from_bytes(rest)));
        } else if bytes == b"-t" || bytes == b"--title" {
            let value = parse_value(&args, &mut index, None, &arg.to_string_lossy())?;
            title = Some(
                value
                    .into_string()
                    .map_err(|_| "Некорректная кодировка заголовка.".to_owned())?,
            );
        } else if let Some(rest) = bytes.strip_prefix(b"--title=") {
            let text = std::str::from_utf8(rest)
                .map_err(|_| "Некорректная кодировка заголовка.".to_owned())?;
            title = Some(text.to_owned());
        } else if let Some(rest) = bytes.strip_prefix(b"-t") {
            let text = std::str::from_utf8(rest)
                .map_err(|_| "Некорректная кодировка заголовка.".to_owned())?;
            title = Some(text.to_owned());
        } else if bytes.starts_with(b"-") {
            return Err(format!("Неизвестный параметр {}.", arg.to_string_lossy()));
        } else {
            return Err(
                "Проверьте параметры запуска. Справка доступна по команде plume-terminal --help."
                    .to_owned(),
            );
        }
        index += 1;
    }

    if (preferences && (directory.is_some() || title.is_some() || command.is_some() || hold))
        || (hold && command.is_none())
    {
        return Err(
            "Проверьте параметры запуска. Справка доступна по команде plume-terminal --help."
                .to_owned(),
        );
    }

    let directory = match directory {
        Some(dir) => {
            if dir.as_os_str().is_empty() || !dir.is_dir() {
                return Err(format!("Папка «{}» недоступна.", dir.display()));
            }
            Some(std::fs::canonicalize(&dir).unwrap_or(dir))
        }
        None => None,
    };

    Ok(ParseResult::Run(Cli {
        directory,
        title,
        command,
        hold,
        preferences,
    }))
}

fn clamp_font_scale(current: f64, steps: i32) -> f64 {
    let next = if steps != 0 {
        ((current * 10.0).round() + steps as f64) / 10.0
    } else {
        1.0
    };
    next.clamp(0.5, 3.0)
}

fn path_to_cstring(path: &Path) -> CString {
    CString::new(path.as_os_str().as_bytes()).unwrap_or_else(|_| c"/".to_owned())
}

fn executable_shell(path: &Path) -> bool {
    path.is_absolute()
        && path.is_file()
        && rustix::fs::access(path, rustix::fs::Access::EXEC_OK).is_ok()
}

fn default_shell(prefs: &Prefs) -> String {
    if let Some(shell) = prefs.shell()
        && executable_shell(Path::new(&shell))
    {
        return shell;
    }
    if let Some(shell) = env::var_os("SHELL")
        && executable_shell(Path::new(&shell))
        && let Ok(text) = shell.into_string()
    {
        return text;
    }
    terminal::user_shell().unwrap_or_else(|| "/bin/sh".to_owned())
}

struct Tab {
    terminal: gtk::Widget,
    page: gtk::ScrolledWindow,
    label: gtk::Label,
    directory: PathBuf,
    zoom_remainder: Cell<f64>,
    pid: Cell<i32>,
    is_command: bool,
}

impl Tab {
    fn is_busy(&self) -> bool {
        terminal::is_busy(&self.terminal, self.pid.get(), self.is_command)
    }
}

struct TermState {
    app: gtk::Application,
    window: gtk::ApplicationWindow,
    notebook: gtk::Notebook,
    find_bar: gtk::Box,
    entry: gtk::SearchEntry,
    style: gtk::CssProvider,
    menu: gio::Menu,
    prefs: RefCell<Prefs>,
    title: Option<String>,
    hold: bool,
    confirming: Cell<bool>,
    exit_status: Rc<Cell<i32>>,
    tabs: RefCell<Vec<Rc<Tab>>>,
}

impl TermState {
    fn current_tab(&self) -> Option<Rc<Tab>> {
        let page = self.notebook.nth_page(self.notebook.current_page())?;
        self.tab_for_page(&page)
    }

    fn tab_for_page(&self, page: &gtk::Widget) -> Option<Rc<Tab>> {
        self.tabs
            .borrow()
            .iter()
            .find(|tab| tab.page.upcast_ref::<gtk::Widget>() == page)
            .cloned()
    }

    fn apply_tab(&self, tab: &Tab) {
        self.prefs.borrow().apply(&tab.terminal, &tab.page);
    }

    fn reload_prefs(&self) {
        let prefs = Prefs::load();
        self.style.load_from_string(&format!(
            ".terminal-page vte-terminal {{ padding: {}px; }}",
            prefs.padding()
        ));
        self.prefs.replace(prefs);
        for tab in self.tabs.borrow().iter() {
            self.apply_tab(tab);
        }
    }

    fn show_title(&self, tab: &Tab) {
        let label_text = tab.label.text();
        let title = self.title.as_deref().unwrap_or(label_text.as_str());
        self.window.set_title(Some(title));
    }

    fn find_text(&self, backwards: bool) {
        let Some(tab) = self.current_tab() else {
            return;
        };
        let text = self.entry.text();
        self.entry.remove_css_class("error");
        if text.is_empty() {
            terminal::search_clear(&tab.terminal);
            return;
        }
        if !terminal::search(&tab.terminal, &text, backwards) {
            self.entry.add_css_class("error");
        }
    }

    fn find_changed(&self) {
        let Some(tab) = self.current_tab() else {
            return;
        };
        terminal::search_clear(&tab.terminal);
        self.find_text(false);
    }

    fn stop_search(&self) {
        self.find_bar.set_visible(false);
        for tab in self.tabs.borrow().iter() {
            terminal::search_clear(&tab.terminal);
        }
        if let Some(tab) = self.current_tab() {
            tab.terminal.grab_focus();
        }
    }

    fn remove_tab(&self, tab: &Rc<Tab>) {
        let Some(index) = self.notebook.page_num(&tab.page) else {
            return;
        };
        if self.notebook.n_pages() == 1 {
            self.window.destroy();
            return;
        }
        let pos = self
            .tabs
            .borrow()
            .iter()
            .position(|item| Rc::ptr_eq(item, tab));
        if let Some(pos) = pos {
            self.tabs.borrow_mut().remove(pos);
        }
        self.notebook.remove_page(Some(index));
        self.notebook.set_show_tabs(self.notebook.n_pages() > 1);
    }

    fn confirm_close(self: &Rc<Self>, target: Option<Rc<Tab>>, question: &str) {
        if self.confirming.get() {
            return;
        }
        self.confirming.set(true);
        let dialog = gtk::AlertDialog::builder()
            .message(question)
            .detail("Запущенные процессы могут завершиться, а несохранённые данные потеряться.")
            .buttons(["Отмена", "Закрыть"])
            .default_button(0)
            .cancel_button(0)
            .build();
        let weak = Rc::downgrade(self);
        dialog.choose(Some(&self.window), gio::Cancellable::NONE, move |answer| {
            let Some(state) = weak.upgrade() else { return };
            state.confirming.set(false);
            if answer != Ok(1) {
                return;
            }
            match target {
                None => state.window.destroy(),
                Some(tab) => {
                    if tab.page.root().is_some() {
                        state.remove_tab(&tab);
                    }
                }
            }
        });
    }

    fn request_close_tab(self: &Rc<Self>, tab: &Rc<Tab>) {
        if self.prefs.borrow().confirm_close() && tab.is_busy() {
            self.confirm_close(Some(tab.clone()), "Закрыть вкладку с активной командой?");
        } else {
            self.remove_tab(tab);
        }
    }

    fn new_directory(&self) -> PathBuf {
        if self.prefs.borrow().inherit_directory()
            && let Some(tab) = self.current_tab()
        {
            let pid = tab.pid.get();
            if pid > 0
                && let Ok(cwd) = std::fs::read_link(format!("/proc/{pid}/cwd"))
                && cwd.is_dir()
            {
                return cwd;
            }
            if tab.directory.is_dir() {
                return tab.directory.clone();
            }
        }
        if let Some(dir) = self.prefs.borrow().directory() {
            let path = PathBuf::from(dir);
            if path.is_absolute() && path.is_dir() {
                return path;
            }
        }
        glib::home_dir()
    }

    fn change_zoom(&self, tab: &Tab, steps: i32) {
        let scale = terminal::font_scale(&tab.terminal);
        terminal::set_font_scale(&tab.terminal, clamp_font_scale(scale, steps));
    }

    fn new_tab(
        self: &Rc<Self>,
        directory: Option<&Path>,
        command: Option<&[OsString]>,
    ) {
        let is_command = command.is_some();
        let dir = directory
            .map(Path::to_path_buf)
            .or_else(|| command.and_then(|_| env::current_dir().ok()))
            .unwrap_or_else(|| self.new_directory());

        let page = gtk::ScrolledWindow::new();
        page.add_css_class("terminal-page");
        let term = terminal::new_widget(&self.menu);
        page.set_child(Some(&term));

        let label_text = dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| dir.to_string_lossy().into_owned());
        let label = gtk::Label::new(Some(&label_text));
        label.set_ellipsize(pango::EllipsizeMode::End);
        label.set_max_width_chars(24);
        label.set_hexpand(true);

        let header = gtk::Box::new(Orientation::Horizontal, 8);
        let close = plume::icon_button(c"window-close-symbolic", c"Закрыть вкладку");
        header.append(&label);
        header.append(&close);

        let tab = Rc::new(Tab {
            terminal: term.clone(),
            page: page.clone(),
            label,
            directory: dir.clone(),
            zoom_remainder: Cell::new(0.0),
            pid: Cell::new(0),
            is_command,
        });

        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        wheel.connect_scroll(glib::clone!(
            #[weak(rename_to = state)]
            self,
            #[weak]
            tab,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, _, mut dy| {
                let mods = controller.current_event_state();
                if !mods.contains(gdk::ModifierType::CONTROL_MASK) || dy == 0.0 {
                    tab.zoom_remainder.set(0.0);
                    return glib::Propagation::Proceed;
                }
                if controller.unit() == gdk::ScrollUnit::Surface {
                    dy /= 32.0;
                }
                let rem = tab.zoom_remainder.get() - dy;
                let steps = rem as i32;
                if steps != 0 {
                    tab.zoom_remainder.set(rem - steps as f64);
                    state.change_zoom(&tab, steps);
                } else {
                    tab.zoom_remainder.set(rem);
                }
                glib::Propagation::Stop
            }
        ));
        wheel.connect_scroll_end(glib::clone!(
            #[weak]
            tab,
            move |_| tab.zoom_remainder.set(0.0)
        ));
        term.add_controller(wheel);

        self.apply_tab(&tab);

        close.connect_clicked(glib::clone!(
            #[weak(rename_to = state)]
            self,
            #[weak]
            tab,
            move |_| state.request_close_tab(&tab)
        ));

        self.tabs.borrow_mut().push(tab.clone());
        let index = self.notebook.append_page(&page, Some(&header));
        self.notebook.set_tab_reorderable(&page, true);
        self.notebook.set_show_tabs(index > 0);
        self.notebook.set_current_page(Some(index));
        term.grab_focus();

        let state_weak = Rc::downgrade(self);
        let tab_weak = Rc::downgrade(&tab);
        terminal::connect_exit(&term, move |code| {
            let (Some(state), Some(tab)) = (state_weak.upgrade(), tab_weak.upgrade()) else {
                return;
            };
            if tab.terminal.root().is_none() {
                return;
            }
            tab.pid.set(0);
            if tab.is_command {
                state.exit_status.set(code);
            }
            if tab.is_command && state.hold {
                terminal::feed(&tab.terminal, &format!("\r\nПроцесс завершён с кодом {code}.\r\n"));
                terminal::set_input_enabled(&tab.terminal, false);
            } else {
                state.remove_tab(&tab);
            }
        });

        let state_weak = Rc::downgrade(self);
        let tab_weak = Rc::downgrade(&tab);
        terminal::connect_title(&term, move |title| {
            let (Some(state), Some(tab)) = (state_weak.upgrade(), tab_weak.upgrade()) else {
                return;
            };
            let title = if title.is_empty() {
                "Терминал Plume"
            } else {
                title
            };
            tab.label.set_text(title);
            tab.label.set_tooltip_text(Some(title));
            if state
                .current_tab()
                .is_some_and(|current| Rc::ptr_eq(&current, &tab))
            {
                state.show_title(&tab);
            }
        });

        let argv: Vec<CString> = match command {
            Some(cmd) => match cmd
                .iter()
                .map(|part| CString::new(part.as_bytes()))
                .collect::<Result<Vec<_>, _>>()
            {
                Ok(v) => v,
                Err(_) => {
                    terminal::feed(&term, "Ошибка: аргумент содержит нулевой байт.\r\n");
                    terminal::set_input_enabled(&term, false);
                    return;
                }
            },
            None => vec![
                CString::new(default_shell(&self.prefs.borrow())).unwrap_or_else(|_| c"/bin/sh".to_owned()),
            ],
        };
        let cwd = path_to_cstring(&dir);
        let state_weak = Rc::downgrade(self);
        let tab_weak = Rc::downgrade(&tab);
        terminal::spawn(&term, &cwd, &argv, move |result| {
            let (Some(state), Some(tab)) = (state_weak.upgrade(), tab_weak.upgrade()) else {
                return;
            };
            match result {
                Ok(pid) => tab.pid.set(pid),
                Err(error) => {
                    state.exit_status.set(127);
                    if tab.is_command && !state.hold {
                        eprintln!("Не удалось запустить процесс. {error}");
                        state.remove_tab(&tab);
                    } else {
                        let message = format!(
                            "Не удалось запустить процесс.\r\n{error}\r\n\
                             Проверьте настройки и откройте новую вкладку (Ctrl+Shift+T).\r\n"
                        );
                        terminal::feed(&tab.terminal, &message);
                        terminal::set_input_enabled(&tab.terminal, false);
                    }
                }
            }
        });
    }

    fn activate_action(self: &Rc<Self>, name: &str) {
        let Some(tab) = self.current_tab() else {
            return;
        };
        match name {
            "new-tab" => {
                self.stop_search();
                self.new_tab(None, None);
            }
            "new-window" => {
                let dir = self.new_directory();
                let arg = format!("--directory={}", dir.to_string_lossy());
                if let Ok(arg) = CString::new(arg) {
                    plume::start(c"plume-terminal", Some(&arg));
                }
            }
            "close-tab" => self.request_close_tab(&tab),
            "previous" | "next" => {
                let count = self.notebook.n_pages() as isize;
                let current = self.notebook.current_page().unwrap_or(0) as isize;
                let step = if name == "next" { 1 } else { -1 };
                let target = (current + step).rem_euclid(count) as u32;
                self.notebook.set_current_page(Some(target));
            }
            "copy" => terminal::copy(&tab.terminal),
            "paste" => terminal::paste(&tab.terminal),
            "select-all" => terminal::select_all(&tab.terminal),
            "find" => {
                self.find_bar.set_visible(true);
                self.entry.grab_focus();
                self.entry.select_region(0, -1);
                self.find_changed();
            }
            "zoom-in" => {
                tab.zoom_remainder.set(0.0);
                self.change_zoom(&tab, 1);
            }
            "zoom-out" => {
                tab.zoom_remainder.set(0.0);
                self.change_zoom(&tab, -1);
            }
            "zoom-reset" => {
                tab.zoom_remainder.set(0.0);
                self.change_zoom(&tab, 0);
            }
            "preferences" => terminal::show_prefs(&self.app, Some(&self.window)),
            _ => {}
        }
    }

    fn install_actions(self: &Rc<Self>) {
        let actions: &[(&str, Option<&str>, &[&str])] = &[
            ("new-tab", Some("Новая вкладка"), &["<Control><Shift>t"]),
            ("new-window", Some("Новое окно"), &["<Control><Shift>n"]),
            ("close-tab", Some("Закрыть вкладку"), &["<Control><Shift>w"]),
            ("previous", None, &["<Control>Page_Up", "<Control><Shift>Tab"]),
            ("next", None, &["<Control>Page_Down", "<Control>Tab"]),
            ("copy", Some("Копировать"), &["<Control><Shift>c"]),
            ("paste", Some("Вставить"), &["<Control><Shift>v", "<Shift>Insert"]),
            ("select-all", Some("Выделить всё"), &["<Control><Shift>a"]),
            ("find", Some("Найти"), &["<Control><Shift>f"]),
            ("zoom-in", Some("Увеличить"), &["<Control>plus", "<Control>equal"]),
            ("zoom-out", Some("Уменьшить"), &["<Control>minus"]),
            ("zoom-reset", Some("Исходный масштаб"), &["<Control>0"]),
            ("preferences", Some("Настройки"), &["<Control>comma"]),
        ];
        let keys = gtk::ShortcutController::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        self.window.add_controller(keys.clone());

        let mut section: Option<gio::Menu> = None;
        for &(name, label, accels) in actions {
            let action = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(state) = weak.upgrade() {
                    state.activate_action(name);
                }
            });
            self.window.add_action(&action);
            let id = format!("win.{name}");
            self.app.set_accels_for_action(&id, accels);
            // Handle terminal shortcuts before VTE sends keystrokes to the PTY,
            // without hijacking edit shortcuts (e.g. Shift+Insert) from the Find entry.
            let is_edit_shortcut = matches!(name, "copy" | "paste" | "select-all");
            if is_edit_shortcut {
                let entry_weak = self.entry.downgrade();
                let id_owned = id.clone();
                for &accel in accels {
                    let trigger = gtk::ShortcutTrigger::parse_string(accel);
                    let id_cb = id_owned.clone();
                    let entry_cb = entry_weak.clone();
                    let action = gtk::CallbackAction::new(move |win, _| {
                        if entry_cb.upgrade().is_some_and(|e| e.has_focus()) {
                            return glib::Propagation::Proceed;
                        }
                        let _ = gtk::prelude::WidgetExt::activate_action(win, &id_cb, None);
                        glib::Propagation::Stop
                    });
                    keys.add_shortcut(gtk::Shortcut::new(trigger, Some(action)));
                }
            } else {
                for &accel in accels {
                    let trigger = gtk::ShortcutTrigger::parse_string(accel);
                    let shortcut = gtk::Shortcut::new(trigger, Some(gtk::NamedAction::new(&id)));
                    keys.add_shortcut(shortcut);
                }
            }
            let Some(label) = label else { continue };
            if section.is_none() || matches!(name, "copy" | "zoom-in" | "preferences") {
                let group = gio::Menu::new();
                self.menu.append_section(None, &group);
                section = Some(group);
            }
            if let Some(group) = &section {
                group.append(Some(label), Some(&id));
            }
        }
    }
}

fn header_button(icon: &std::ffi::CStr, tip: &std::ffi::CStr, action: &str) -> gtk::Button {
    let button = plume::icon_button(icon, tip);
    button.set_action_name(Some(action));
    button
}

fn main() -> ExitCode {
    let cli = match parse_args(env::args_os().skip(1).collect()) {
        Ok(ParseResult::Help) => {
            print!("{HELP_TEXT}");
            return ExitCode::SUCCESS;
        }
        Ok(ParseResult::Run(cli)) => cli,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };

    glib::set_application_name("Терминал Plume");
    let app = gtk::Application::new(
        Some("org.plume.Terminal"),
        gio::ApplicationFlags::NON_UNIQUE,
    );
    let exit_status = Rc::new(Cell::new(0));
    let cli = Rc::new(cli);
    let status_ref = exit_status.clone();
    let active_state: Rc<RefCell<Option<Rc<TermState>>>> = Rc::default();

    app.connect_activate(move |gtk_app| {
        plume::install_style(gtk_app);
        plume::stylesheet(c"terminal.css");
        if cli.preferences {
            terminal::show_prefs(gtk_app, None);
            return;
        }

        let window = plume::app_window(gtk_app);
        window.add_css_class("plume-terminal");
        window.set_default_size(874, 556);
        window.set_icon_name(Some("plume-terminal"));

        let header = plume::header_bar();
        header.pack_start(&header_button(
            c"list-add-symbolic",
            c"Новая вкладка (Ctrl+Shift+T)",
            "win.new-tab",
        ));
        let menu = gio::Menu::new();
        let menu_button = gtk::MenuButton::new();
        menu_button.set_icon_name("open-menu-symbolic");
        menu_button.set_menu_model(Some(&menu));
        menu_button.set_tooltip_text(Some("Меню терминала"));
        header.pack_end(&menu_button);
        header.pack_end(&header_button(
            c"preferences-system-symbolic",
            c"Настройки терминала (Ctrl+,)",
            "win.preferences",
        ));
        header.pack_end(&header_button(
            c"system-search-symbolic",
            c"Найти (Ctrl+Shift+F)",
            "win.find",
        ));
        window.set_titlebar(Some(&header));

        let find_bar = gtk::Box::new(Orientation::Horizontal, 8);
        find_bar.add_css_class("terminal-search");
        find_bar.set_visible(false);
        let entry = gtk::SearchEntry::new();
        entry.set_placeholder_text(Some("Найти в терминале"));
        entry.set_hexpand(true);
        let prev = plume::icon_button(c"go-up-symbolic", c"Предыдущее совпадение");
        let next = plume::icon_button(c"go-down-symbolic", c"Следующее совпадение");
        let close = plume::icon_button(c"window-close-symbolic", c"Закрыть поиск (Esc)");
        find_bar.append(&entry);
        find_bar.append(&prev);
        find_bar.append(&next);
        find_bar.append(&close);

        let notebook = gtk::Notebook::new();
        notebook.set_show_border(false);
        notebook.set_scrollable(true);
        notebook.set_vexpand(true);

        let root = gtk::Box::new(Orientation::Vertical, 0);
        root.append(&find_bar);
        root.append(&notebook);
        window.set_child(Some(&root));

        let style = gtk::CssProvider::new();
        let display_for_style = WidgetExt::display(&window);
        gtk::style_context_add_provider_for_display(
            &display_for_style,
            &style,
            gtk::STYLE_PROVIDER_PRIORITY_USER + 4,
        );
        let style_cleanup = style.clone();
        window.connect_destroy(move |_| {
            gtk::style_context_remove_provider_for_display(&display_for_style, &style_cleanup);
        });

        let state = Rc::new(TermState {
            app: gtk_app.clone(),
            window: window.clone(),
            notebook,
            find_bar,
            entry,
            style,
            menu,
            prefs: RefCell::new(Prefs::load()),
            title: cli.title.clone(),
            hold: cli.hold,
            confirming: Cell::new(false),
            exit_status: status_ref.clone(),
            tabs: RefCell::default(),
        });
        state.install_actions();

        state.entry.connect_changed(glib::clone!(
            #[weak]
            state,
            move |_| state.find_changed()
        ));
        state.entry.connect_activate(glib::clone!(
            #[weak]
            state,
            move |_| state.find_text(false)
        ));
        state.entry.connect_next_match(glib::clone!(
            #[weak]
            state,
            move |_| state.find_text(false)
        ));
        state.entry.connect_previous_match(glib::clone!(
            #[weak]
            state,
            move |_| state.find_text(true)
        ));
        state.entry.connect_stop_search(glib::clone!(
            #[weak]
            state,
            move |_| state.stop_search()
        ));
        prev.connect_clicked(glib::clone!(
            #[weak]
            state,
            move |_| state.find_text(true)
        ));
        next.connect_clicked(glib::clone!(
            #[weak]
            state,
            move |_| state.find_text(false)
        ));
        close.connect_clicked(glib::clone!(
            #[weak]
            state,
            move |_| state.stop_search()
        ));

        state.notebook.connect_switch_page(glib::clone!(
            #[weak]
            state,
            move |_, page, _| {
                let page = page.clone();
                glib::idle_add_local_once(glib::clone!(
                    #[weak]
                    state,
                    move || {
                        if let Some(tab) = state.tab_for_page(&page) {
                            state.show_title(&tab);
                            if state.find_bar.is_visible() {
                                state.find_changed();
                            } else {
                                tab.terminal.grab_focus();
                            }
                        }
                    }
                ));
            }
        ));
        window.connect_close_request(glib::clone!(
            #[weak]
            state,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_| {
                if !state.prefs.borrow().confirm_close() {
                    return glib::Propagation::Proceed;
                }
                let count = state.notebook.n_pages();
                if count > 1 {
                    state.confirm_close(None, "Закрыть все вкладки терминала?");
                    glib::Propagation::Stop
                } else if count == 1
                    && state.current_tab().is_some_and(|tab| tab.is_busy())
                {
                    state.confirm_close(None, "Закрыть терминал с активной командой?");
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));

        state.reload_prefs();
        plume::watch(
            &window,
            "terminal.ini",
            glib::clone!(
                #[weak]
                state,
                move || state.reload_prefs()
            ),
        );
        plume::watch(
            &window,
            "theme.ini",
            glib::clone!(
                #[weak]
                state,
                move || state.reload_prefs()
            ),
        );

        let slot_weak = Rc::downgrade(&active_state);
        window.connect_destroy(move |_| {
            if let Some(slot) = slot_weak.upgrade() {
                slot.borrow_mut().take();
            }
        });
        active_state.replace(Some(state.clone()));

        state.new_tab(cli.directory.as_deref(), cli.command.as_deref());
        window.present();
    });

    let code = app.run_with_args(&["plume-terminal"]);
    if code != glib::ExitCode::SUCCESS {
        ExitCode::from(u8::from(code))
    } else {
        ExitCode::from(exit_status.get() as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vec_os(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_help_and_unicode_title_before_display() {
        assert_eq!(
            parse_args(vec_os(&["--title", "Обновление — Plume", "--help"])),
            Ok(ParseResult::Help)
        );
        assert!(HELP_TEXT.contains("--preferences") && HELP_TEXT.contains("--execute"));
    }

    #[test]
    fn preserves_child_flags_verbatim() {
        let parsed = parse_args(vec_os(&["-t", "Test", "-e", "sh", "-c", "true", "--help"]));
        assert_eq!(
            parsed,
            Ok(ParseResult::Run(Cli {
                directory: None,
                title: Some("Test".into()),
                command: Some(vec_os(&["sh", "-c", "true", "--help"])),
                hold: false,
                preferences: false,
            }))
        );
    }

    #[test]
    fn rejects_missing_commands_and_conflicting_flags() {
        for flag in ["-e", "--execute", "--"] {
            assert!(parse_args(vec_os(&[flag])).unwrap_err().contains("команду"));
            assert!(parse_args(vec_os(&[flag, ""])).is_err());
        }
        assert!(parse_args(vec_os(&["--hold"])).is_err());
        assert!(parse_args(vec_os(&["--preferences", "-e", "true"])).is_err());
        assert!(parse_args(vec_os(&["--unknown"])).is_err());
        assert!(parse_args(vec_os(&["-d", "/nonexistent/plume/dir", "-e", "true"]))
            .unwrap_err()
            .contains("Папка"));
    }

    #[test]
    fn font_scale_steps_and_clamps() {
        assert_eq!(clamp_font_scale(1.0, 1), 1.1);
        assert_eq!(clamp_font_scale(1.4, 0), 1.0);
        assert_eq!(clamp_font_scale(0.5, -1), 0.5);
        assert_eq!(clamp_font_scale(3.0, 1), 3.0);
    }
}
