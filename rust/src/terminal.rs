//! Pure Rust VTE terminal wrapper, input handling, and preferences dialog
//! (replaces `plume-terminal-settings.c`, `plume-terminal-input.c`, and `rust/src/terminal.c`).

use crate::{label, ui};
use gtk::{
    gdk, gio,
    glib::{self, translate::*},
    pango,
    prelude::*,
};
use std::{
    cell::Cell,
    ffi::{CStr, CString, c_char, c_double, c_int, c_long, c_uint, c_void},
    path::{Path, PathBuf},
    ptr,
    rc::Rc,
};

const GROUP: &str = "Terminal";
const SCHEMES: &[&str] = &["system", "dark", "light", "ocean", "paper", "custom"];
const SHAPES: &[&str] = &["block", "ibeam", "underline"];

const SCHEME_SYSTEM: usize = 0;
const SCHEME_DARK: usize = 1;
const SCHEME_LIGHT: usize = 2;
const SCHEME_OCEAN: usize = 3;
const SCHEME_PAPER: usize = 4;
const SCHEME_CUSTOM: usize = 5;

const VTE_FORMAT_TEXT: c_int = 1;
const VTE_CURSOR_BLINK_ON: c_int = 1;
const VTE_CURSOR_BLINK_OFF: c_int = 2;
const VTE_PTY_DEFAULT: c_uint = 0;
const VTE_REGEX_FLAGS_DEFAULT: u32 = 1075314688;
const PCRE2_MULTILINE: u32 = 1024;
const PCRE2_CASELESS: u32 = 8;
const G_SPAWN_SEARCH_PATH: c_uint = 4;

type VteTerminal = gtk::ffi::GtkWidget;
type VtePty = c_void;
type VteRegex = c_void;
type VteEventContext = c_void;

type VteSpawnAsyncCb = Option<
    unsafe extern "C" fn(*mut VteTerminal, glib::ffi::GPid, *mut glib::ffi::GError, *mut c_void),
>;

unsafe extern "C" {
    fn tcgetpgrp(fd: c_int) -> c_int;
    fn vte_terminal_new() -> *mut gtk::ffi::GtkWidget;
    fn vte_get_user_shell() -> *mut c_char;
    fn vte_terminal_set_size(terminal: *mut VteTerminal, columns: c_long, rows: c_long);
    fn vte_terminal_set_colors(
        terminal: *mut VteTerminal,
        foreground: *const gdk::ffi::GdkRGBA,
        background: *const gdk::ffi::GdkRGBA,
        palette: *const gdk::ffi::GdkRGBA,
        palette_size: usize,
    );
    fn vte_terminal_set_color_cursor(
        terminal: *mut VteTerminal,
        cursor_background: *const gdk::ffi::GdkRGBA,
    );
    fn vte_terminal_set_color_cursor_foreground(
        terminal: *mut VteTerminal,
        cursor_foreground: *const gdk::ffi::GdkRGBA,
    );
    fn vte_terminal_set_cursor_shape(terminal: *mut VteTerminal, shape: c_int);
    fn vte_terminal_set_cursor_blink_mode(terminal: *mut VteTerminal, mode: c_int);
    fn vte_terminal_set_font(
        terminal: *mut VteTerminal,
        font_desc: *const pango::ffi::PangoFontDescription,
    );
    fn vte_terminal_set_scrollback_lines(terminal: *mut VteTerminal, lines: c_long);
    fn vte_terminal_set_scroll_on_output(terminal: *mut VteTerminal, scroll: glib::ffi::gboolean);
    fn vte_terminal_set_scroll_on_keystroke(
        terminal: *mut VteTerminal,
        scroll: glib::ffi::gboolean,
    );
    fn vte_terminal_set_audible_bell(terminal: *mut VteTerminal, is_audible: glib::ffi::gboolean);
    fn vte_terminal_set_scroll_unit_is_pixels(
        terminal: *mut VteTerminal,
        enable: glib::ffi::gboolean,
    );
    fn vte_terminal_search_set_wrap_around(
        terminal: *mut VteTerminal,
        wrap_around: glib::ffi::gboolean,
    );
    fn vte_terminal_get_font_scale(terminal: *mut VteTerminal) -> c_double;
    fn vte_terminal_set_font_scale(terminal: *mut VteTerminal, scale: c_double);
    fn vte_terminal_get_has_selection(terminal: *mut VteTerminal) -> glib::ffi::gboolean;
    fn vte_terminal_copy_clipboard_format(terminal: *mut VteTerminal, format: c_int);
    fn vte_terminal_paste_clipboard(terminal: *mut VteTerminal);
    fn vte_terminal_paste_text(terminal: *mut VteTerminal, text: *const c_char);
    fn vte_terminal_select_all(terminal: *mut VteTerminal);
    fn vte_terminal_feed(terminal: *mut VteTerminal, data: *const c_char, length: isize);
    fn vte_terminal_get_input_enabled(terminal: *mut VteTerminal) -> glib::ffi::gboolean;
    fn vte_terminal_set_input_enabled(terminal: *mut VteTerminal, enabled: glib::ffi::gboolean);
    fn vte_terminal_search_get_regex(terminal: *mut VteTerminal) -> *mut VteRegex;
    fn vte_terminal_search_set_regex(
        terminal: *mut VteTerminal,
        regex: *mut VteRegex,
        flags: u32,
    );
    fn vte_terminal_search_find_previous(terminal: *mut VteTerminal) -> glib::ffi::gboolean;
    fn vte_terminal_search_find_next(terminal: *mut VteTerminal) -> glib::ffi::gboolean;
    fn vte_regex_new_for_search(
        pattern: *const c_char,
        pattern_length: isize,
        flags: u32,
        error: *mut *mut glib::ffi::GError,
    ) -> *mut VteRegex;
    fn vte_regex_new_for_match(
        pattern: *const c_char,
        pattern_length: isize,
        flags: u32,
        error: *mut *mut glib::ffi::GError,
    ) -> *mut VteRegex;
    fn vte_regex_unref(regex: *mut VteRegex);
    fn vte_terminal_get_pty(terminal: *mut VteTerminal) -> *mut VtePty;
    fn vte_pty_get_fd(pty: *mut VtePty) -> c_int;
    fn vte_terminal_get_termprop_string(
        terminal: *mut VteTerminal,
        prop: *const c_char,
        size: *mut usize,
    ) -> *const c_char;
    fn vte_terminal_spawn_async(
        terminal: *mut VteTerminal,
        pty_flags: c_uint,
        working_directory: *const c_char,
        argv: *const *const c_char,
        envv: *const *const c_char,
        spawn_flags: c_uint,
        child_setup: *const c_void,
        child_setup_data: *mut c_void,
        child_setup_data_destroy: *const c_void,
        timeout: c_int,
        cancellable: *mut gio::ffi::GCancellable,
        callback: VteSpawnAsyncCb,
        user_data: *mut c_void,
    );
    fn vte_terminal_set_allow_hyperlink(
        terminal: *mut VteTerminal,
        allow_hyperlink: glib::ffi::gboolean,
    );
    fn vte_terminal_match_add_regex(
        terminal: *mut VteTerminal,
        regex: *mut VteRegex,
        flags: u32,
    ) -> c_int;
    fn vte_terminal_match_set_cursor_name(
        terminal: *mut VteTerminal,
        tag: c_int,
        cursor_name: *const c_char,
    );
    fn vte_terminal_check_hyperlink_at(
        terminal: *mut VteTerminal,
        x: c_double,
        y: c_double,
    ) -> *mut c_char;
    fn vte_terminal_check_match_at(
        terminal: *mut VteTerminal,
        x: c_double,
        y: c_double,
        tag: *mut c_int,
    ) -> *mut c_char;
    fn vte_event_context_get_coordinates(
        context: *const VteEventContext,
        x: *mut c_double,
        y: *mut c_double,
    ) -> glib::ffi::gboolean;
    fn vte_terminal_set_context_menu_model(
        terminal: *mut VteTerminal,
        model: *mut gio::ffi::GMenuModel,
    );
}

#[derive(Clone, Debug)]
pub struct Prefs {
    family: String,
    size: i32,
    padding: i32,
    opacity: i32,
    scrollback: i32,
    scheme: usize,
    shape: usize,
    blink: bool,
    bell: bool,
    scrollbar: bool,
    scroll_output: bool,
    inherit_directory: bool,
    confirm_close: bool,
    confirm_paste: bool,
    shell: String,
    directory: String,
    foreground: gdk::RGBA,
    background: gdk::RGBA,
    cursor: gdk::RGBA,
}

fn settings_path() -> PathBuf {
    glib::user_config_dir().join("plume/terminal.ini")
}

fn key_int(file: &glib::KeyFile, key: &str, fallback: i32, min: i32, max: i32) -> i32 {
    file.integer(GROUP, key)
        .ok()
        .filter(|&v| v >= min && v <= max)
        .unwrap_or(fallback)
}

fn key_bool(file: &glib::KeyFile, key: &str, fallback: bool) -> bool {
    file.boolean(GROUP, key).unwrap_or(fallback)
}

fn key_choice(file: &glib::KeyFile, key: &str, names: &[&str]) -> usize {
    let Ok(val) = file.string(GROUP, key) else {
        return 0;
    };
    names.iter().position(|&n| n == val.as_str()).unwrap_or(0)
}

fn scheme_colors(idx: usize) -> (&'static str, &'static str, &'static str) {
    match idx {
        SCHEME_LIGHT => ("#202631", "#f6f7f9", "#195eb3"),
        SCHEME_OCEAN => ("#d9eff7", "#0c2533", "#69e4d2"),
        SCHEME_PAPER => ("#423729", "#fbf2dd", "#a4471d"),
        _ => ("#e3e8ef", "#16181c", "#82baff"),
    }
}

fn apply_scheme(prefs: &mut Prefs) {
    if prefs.scheme == SCHEME_CUSTOM {
        return;
    }
    if prefs.scheme == SCHEME_SYSTEM {
        let t = ui::theme();
        if t.mode == "purple" {
            prefs.foreground = gdk::RGBA::parse("#faf5ff").unwrap();
            prefs.background = gdk::RGBA::parse("#2a1847").unwrap();
            prefs.cursor = gdk::RGBA::parse("#c084fc").unwrap();
            return;
        }
        if t.mode == "custom" {
            let tokens = crate::palette::custom_tokens(&t.tint);
            prefs.foreground = gdk::RGBA::parse(&tokens["fg"]).unwrap();
            prefs.background = gdk::RGBA::parse(&tokens["base"]).unwrap();
            prefs.cursor = gdk::RGBA::parse(&t.accent).unwrap();
            return;
        }
    }
    let idx = if prefs.scheme == SCHEME_SYSTEM {
        if ui::theme().light {
            SCHEME_LIGHT
        } else {
            SCHEME_DARK
        }
    } else {
        prefs.scheme
    };
    let (fg, bg, cur) = scheme_colors(idx);
    prefs.foreground = gdk::RGBA::parse(fg).unwrap();
    prefs.background = gdk::RGBA::parse(bg).unwrap();
    prefs.cursor = gdk::RGBA::parse(cur).unwrap();
}

fn load_color(file: &glib::KeyFile, key: &str, target: &mut gdk::RGBA) {
    if let Ok(text) = file.string(GROUP, key)
        && ui::valid_color(&text)
        && let Ok(parsed) = gdk::RGBA::parse(&text)
    {
        *target = parsed;
    }
}

fn read_prefs(file: &glib::KeyFile) -> Prefs {
    let family = file
        .string(GROUP, "font")
        .ok()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Monospace".to_owned());
    let mut prefs = Prefs {
        family,
        size: key_int(file, "size", 12, 6, 48),
        padding: key_int(file, "padding", 12, 0, 48),
        opacity: key_int(file, "opacity", 100, 50, 100),
        scrollback: key_int(file, "scrollback", 10000, 0, 1_000_000),
        shape: key_choice(file, "cursor_shape", SHAPES),
        blink: key_bool(file, "cursor_blink", true),
        bell: key_bool(file, "bell", false),
        scrollbar: key_bool(file, "scrollbar", true),
        scroll_output: key_bool(file, "scroll_on_output", false),
        inherit_directory: key_bool(file, "inherit_directory", true),
        confirm_close: key_bool(file, "confirm_close", true),
        confirm_paste: key_bool(file, "confirm_paste", true),
        shell: file.string(GROUP, "shell").map(Into::into).unwrap_or_default(),
        directory: file
            .string(GROUP, "directory")
            .map(Into::into)
            .unwrap_or_default(),
        scheme: key_choice(file, "theme", SCHEMES),
        foreground: gdk::RGBA::WHITE,
        background: gdk::RGBA::BLACK,
        cursor: gdk::RGBA::WHITE,
    };
    if prefs.scheme == SCHEME_CUSTOM {
        prefs.scheme = SCHEME_DARK;
        apply_scheme(&mut prefs);
        prefs.scheme = SCHEME_CUSTOM;
        load_color(file, "foreground", &mut prefs.foreground);
        load_color(file, "background", &mut prefs.background);
        load_color(file, "cursor", &mut prefs.cursor);
    } else {
        apply_scheme(&mut prefs);
    }
    prefs
}

fn write_color(file: &glib::KeyFile, key: &str, color: gdk::RGBA) {
    let r = (f64::from(color.red()) * 255.0 + 0.5) as u8;
    let g = (f64::from(color.green()) * 255.0 + 0.5) as u8;
    let b = (f64::from(color.blue()) * 255.0 + 0.5) as u8;
    file.set_string(GROUP, key, &format!("#{r:02x}{g:02x}{b:02x}"));
}

fn save_prefs(prefs: &Prefs) -> Result<(), glib::Error> {
    let path = settings_path();
    if let Some(dir) = path.parent() {
        ui::ensure_dir_0700(dir)?;
    }
    let file = glib::KeyFile::new();
    if let Err(err) = file.load_from_file(&path, glib::KeyFileFlags::KEEP_COMMENTS)
        && !err.matches(glib::FileError::Noent)
    {
        return Err(err);
    }
    file.set_string(GROUP, "font", &prefs.family);
    file.set_integer(GROUP, "size", prefs.size);
    file.set_integer(GROUP, "padding", prefs.padding);
    file.set_integer(GROUP, "opacity", prefs.opacity);
    file.set_integer(GROUP, "scrollback", prefs.scrollback);
    file.set_string(GROUP, "theme", SCHEMES[prefs.scheme]);
    file.set_string(GROUP, "cursor_shape", SHAPES[prefs.shape]);
    file.set_boolean(GROUP, "cursor_blink", prefs.blink);
    file.set_boolean(GROUP, "bell", prefs.bell);
    file.set_boolean(GROUP, "scrollbar", prefs.scrollbar);
    file.set_boolean(GROUP, "scroll_on_output", prefs.scroll_output);
    file.set_boolean(GROUP, "inherit_directory", prefs.inherit_directory);
    file.set_boolean(GROUP, "confirm_close", prefs.confirm_close);
    file.set_boolean(GROUP, "confirm_paste", prefs.confirm_paste);
    file.set_string(GROUP, "shell", &prefs.shell);
    file.set_string(GROUP, "directory", &prefs.directory);
    if prefs.scheme == SCHEME_CUSTOM {
        write_color(&file, "foreground", prefs.foreground);
        write_color(&file, "background", prefs.background);
        write_color(&file, "cursor", prefs.cursor);
    }
    let text = file.to_data();
    ui::atomic_write_0600(&path, text.as_bytes())
}

fn apply_vte_prefs(prefs: &Prefs, terminal: &gtk::Widget) {
    const ANSI: [[&str; 16]; 2] = [
        [
            "#242932", "#ff818e", "#76d798", "#efc276", "#77b2ff", "#c9a3ff", "#65d8db", "#d9dfe7",
            "#8792a1", "#ff9ba4", "#a2ecaf", "#ffda91", "#a5caff", "#dec0ff", "#96eeee", "#ffffff",
        ],
        [
            "#232934", "#b52537", "#117543", "#875709", "#175fb8", "#8239b2", "#0d697c", "#c5cbd3",
            "#586270", "#c83248", "#15794b", "#965a06", "#2669cc", "#9144be", "#0b7280", "#f7f8fa",
        ],
    ];
    let mut bg = prefs.background;
    let light =
        f64::from(bg.red()) * 0.2126 + f64::from(bg.green()) * 0.7152 + f64::from(bg.blue()) * 0.0722
            > 0.55;
    bg = gdk::RGBA::new(bg.red(), bg.green(), bg.blue(), prefs.opacity as f32 / 100.0);
    let palette: Vec<gdk::ffi::GdkRGBA> = ANSI[usize::from(light)]
        .iter()
        .map(|s| unsafe { *gdk::RGBA::parse(*s).unwrap().to_glib_none().0 })
        .collect();
    let fg_raw = unsafe { *prefs.foreground.to_glib_none().0 };
    let bg_raw = unsafe { *bg.to_glib_none().0 };
    let cur_raw = unsafe { *prefs.cursor.to_glib_none().0 };
    let cur_fg_raw = unsafe { *prefs.background.to_glib_none().0 };

    let mut font = pango::FontDescription::new();
    font.set_family(&prefs.family);
    font.set_size(prefs.size * pango::SCALE);

    let ptr = terminal.to_glib_none().0;
    unsafe {
        vte_terminal_set_colors(ptr, &fg_raw, &bg_raw, palette.as_ptr(), palette.len());
        vte_terminal_set_color_cursor(ptr, &cur_raw);
        vte_terminal_set_color_cursor_foreground(ptr, &cur_fg_raw);
        vte_terminal_set_cursor_shape(ptr, prefs.shape as c_int);
        vte_terminal_set_cursor_blink_mode(
            ptr,
            if prefs.blink {
                VTE_CURSOR_BLINK_ON
            } else {
                VTE_CURSOR_BLINK_OFF
            },
        );
        vte_terminal_set_font(ptr, font.to_glib_none().0);
        vte_terminal_set_scrollback_lines(ptr, prefs.scrollback as c_long);
        vte_terminal_set_scroll_on_output(ptr, prefs.scroll_output.into());
        vte_terminal_set_scroll_on_keystroke(ptr, 1);
        vte_terminal_set_audible_bell(ptr, prefs.bell.into());
    }
}

impl Prefs {
    pub fn load() -> Self {
        let file = glib::KeyFile::new();
        let _ = file.load_from_file(settings_path(), glib::KeyFileFlags::NONE);
        read_prefs(&file)
    }

    pub fn padding(&self) -> i32 {
        self.padding
    }

    pub fn shell(&self) -> Option<String> {
        Some(self.shell.clone())
    }

    pub fn directory(&self) -> Option<String> {
        Some(self.directory.clone())
    }

    pub fn inherit_directory(&self) -> bool {
        self.inherit_directory
    }

    pub fn confirm_close(&self) -> bool {
        self.confirm_close
    }

    pub fn apply(&self, terminal: &gtk::Widget, page: &gtk::ScrolledWindow) {
        apply_vte_prefs(self, terminal);
        unsafe { terminal.set_data("confirm-paste", self.confirm_paste) };
        page.set_policy(
            gtk::PolicyType::Never,
            if self.scrollbar {
                gtk::PolicyType::Automatic
            } else {
                gtk::PolicyType::External
            },
        );
    }
}

// --- Input handling (replaces plume-terminal-input.c) ---

fn can_paste(terminal: &gtk::Widget) -> bool {
    terminal.is_mapped() && unsafe { vte_terminal_get_input_enabled(terminal.to_glib_none().0) != 0 }
}

fn paste_text(terminal: &gtk::Widget, text: &str) {
    unsafe { vte_terminal_paste_text(terminal.to_glib_none().0, text.to_glib_none().0) };
}

fn web_address(address: &str) -> bool {
    if address.is_empty() || address.contains([' ', '\r', '\n', '\t']) {
        return false;
    }
    let Ok(uri) = glib::Uri::parse(address, glib::UriFlags::NONE) else {
        return false;
    };
    let host_ok = uri.host().is_some_and(|h| !h.is_empty());
    let no_userinfo = uri.userinfo().is_none();
    let scheme = uri.scheme();
    host_ok && no_userinfo && (scheme == "https" || scheme == "http")
}

fn link_at(terminal: &gtk::Widget, x: f64, y: f64) -> Option<String> {
    let ptr = terminal.to_glib_none().0;
    let raw = unsafe {
        let h = vte_terminal_check_hyperlink_at(ptr, x, y);
        if !h.is_null() {
            h
        } else {
            vte_terminal_check_match_at(ptr, x, y, ptr::null_mut())
        }
    };
    if raw.is_null() {
        return None;
    }
    let addr: String = unsafe { from_glib_full(raw) };
    web_address(&addr).then_some(addr)
}

fn open_link(terminal: &gtk::Widget, address: &str) {
    let Some(root) = terminal.root().and_downcast::<gtk::Window>() else {
        return;
    };
    if !web_address(address) {
        return;
    }
    let dialog = gtk::AlertDialog::builder()
        .message("Открыть ссылку в браузере?")
        .buttons(["Отмена", "Открыть"])
        .default_button(0)
        .cancel_button(0)
        .detail(address)
        .build();
    let term = terminal.clone();
    let addr = address.to_owned();
    dialog.choose(Some(&root), gio::Cancellable::NONE, move |res| {
        let Some(root) = term.root().and_downcast::<gtk::Window>() else {
            return;
        };
        if res != Ok(1) {
            return;
        }
        let launcher = gtk::UriLauncher::new(&addr);
        let term_done = term.clone();
        launcher.launch(Some(&root), gio::Cancellable::NONE, move |res| {
            let Err(err) = res else { return };
            let Some(root) = term_done.root().and_downcast::<gtk::Window>() else {
                return;
            };
            if err.matches(gtk::DialogError::Dismissed) {
                return;
            }
            let err_dialog = gtk::AlertDialog::builder()
                .message("Не удалось открыть ссылку")
                .detail(err.message())
                .build();
            err_dialog.show(Some(&root));
        });
    });
}

fn file_arguments(files: &gdk::FileList) -> Option<String> {
    let mut args = String::new();
    for file in files.files() {
        let path = file
            .path()
            .and_then(|p| p.to_str().map(str::to_owned))
            .unwrap_or_else(|| file.uri().to_string());
        if path.chars().any(|c| c.is_control()) {
            return None;
        }
        let quoted = glib::shell_quote(&path);
        let quoted_str = quoted.to_str()?;
        if !args.is_empty() {
            args.push(' ');
        }
        args.push_str(quoted_str);
    }
    (!args.is_empty()).then_some(args)
}

fn init_input(terminal: &gtk::Widget, menu: &gio::Menu) {
    // Intercept paste-clipboard to confirm multiline pastes.
    let term_paste = terminal.downgrade();
    terminal.connect_local("paste-clipboard", false, move |_| {
        let term_paste = term_paste.upgrade()?;
        let confirm = unsafe {
            term_paste
                .data::<bool>("confirm-paste")
                .is_some_and(|p| *p.as_ref())
        };
        if !confirm {
            return None;
        }
        term_paste.stop_signal_emission_by_name("paste-clipboard");
        let pending = unsafe {
            term_paste
                .data::<bool>("paste-pending")
                .is_some_and(|p| *p.as_ref())
        };
        if !can_paste(&term_paste) || pending {
            return None;
        }
        unsafe { term_paste.set_data("paste-pending", true) };
        let term_cb = term_paste.downgrade();
        term_paste
            .clipboard()
            .read_text_async(gio::Cancellable::NONE, move |res| {
                let Some(term_cb) = term_cb.upgrade() else {
                    return;
                };
                let text = res.ok().flatten();
                let Some(text) = text.filter(|t| !t.is_empty()) else {
                    unsafe { term_cb.set_data("paste-pending", false) };
                    return;
                };
                if !can_paste(&term_cb) {
                    unsafe { term_cb.set_data("paste-pending", false) };
                    return;
                }
                if !text.contains(['\r', '\n']) {
                    unsafe { term_cb.set_data("paste-pending", false) };
                    paste_text(&term_cb, &text);
                    return;
                }
                let dialog = gtk::AlertDialog::builder()
                    .message("Вставить текст с переносами строк?")
                    .buttons(["Отмена", "Вставить"])
                    .default_button(0)
                    .cancel_button(0)
                    .detail("При вставке терминал может сразу выполнить одну или несколько команд.")
                    .build();
                let root = term_cb.root().and_downcast::<gtk::Window>();
                let term_ans = term_cb.downgrade();
                let saved = text.to_string();
                dialog.choose(root.as_ref(), gio::Cancellable::NONE, move |ans| {
                    let Some(term_ans) = term_ans.upgrade() else {
                        return;
                    };
                    unsafe { term_ans.set_data("paste-pending", false) };
                    if ans == Ok(1) && can_paste(&term_ans) {
                        paste_text(&term_ans, &saved);
                    }
                });
            });
        None
    });

    // File drag-and-drop -> shell-quoted arguments.
    let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    target.set_propagation_phase(gtk::PropagationPhase::Capture);
    let term_drop = terminal.downgrade();
    target.connect_drop(move |_, value, _, _| {
        let Some(term_drop) = term_drop.upgrade() else {
            return false;
        };
        if !can_paste(&term_drop) {
            return false;
        }
        let Ok(files) = value.get::<gdk::FileList>() else {
            return false;
        };
        let Some(args) = file_arguments(&files) else {
            term_drop.error_bell();
            return false;
        };
        term_drop.grab_focus();
        paste_text(&term_drop, &args);
        true
    });
    terminal.add_controller(target);

    unsafe {
        let ptr = terminal.to_glib_none().0;
        vte_terminal_set_allow_hyperlink(ptr, 1);
        let pattern = vte_regex_new_for_match(
            c"\\bhttps?://[^\\s<>\"']*[^\\s<>\"'.,;:!?)\\]}]".as_ptr(),
            -1,
            VTE_REGEX_FLAGS_DEFAULT | PCRE2_MULTILINE | PCRE2_CASELESS,
            ptr::null_mut(),
        );
        if !pattern.is_null() {
            let tag = vte_terminal_match_add_regex(ptr, pattern, 0);
            if tag >= 0 {
                vte_terminal_match_set_cursor_name(ptr, tag, c"pointer".as_ptr());
            }
            vte_regex_unref(pattern);
        }
    }

    let click = gtk::GestureClick::new();
    click.set_button(0);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let term_click = terminal.downgrade();
    click.connect_pressed(move |gesture, presses, x, y| {
        let Some(term_click) = term_click.upgrade() else {
            return;
        };
        if !gesture
            .current_event_state()
            .contains(gdk::ModifierType::CONTROL_MASK)
        {
            return;
        }
        let button = gesture.current_button();
        if button == gdk::BUTTON_MIDDLE {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let _ = term_click.activate_action("win.zoom-reset", None);
            return;
        }
        if button != gdk::BUTTON_PRIMARY || presses != 1 {
            return;
        }
        if let Some(addr) = link_at(&term_click, x, y) {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            open_link(&term_click, &addr);
        }
    });
    terminal.add_controller(click);

    let group = gio::SimpleActionGroup::new();
    let open_act = gio::SimpleAction::new("open", Some(glib::VariantTy::STRING));
    let term_open = terminal.downgrade();
    open_act.connect_activate(move |_, param| {
        if let (Some(term_open), Some(addr)) = (term_open.upgrade(), param.and_then(|v| v.get::<String>())) {
            open_link(&term_open, &addr);
        }
    });
    let copy_act = gio::SimpleAction::new("copy", Some(glib::VariantTy::STRING));
    let term_copy = terminal.downgrade();
    copy_act.connect_activate(move |_, param| {
        if let (Some(term_copy), Some(addr)) = (term_copy.upgrade(), param.and_then(|v| v.get::<String>())) {
            term_copy.clipboard().set_text(&addr);
        }
    });
    group.add_action(&open_act);
    group.add_action(&copy_act);
    terminal.insert_action_group("link", Some(&group));

    // setup-context-menu passes a boxed/pointer VteEventContext; connect via g_signal_connect_data.
    unsafe extern "C" fn setup_menu_trampoline(
        term_ptr: *mut VteTerminal,
        context: *const VteEventContext,
        data: *mut c_void,
    ) {
        if context.is_null() {
            return;
        }
        let base_menu = unsafe { &*data.cast::<gio::Menu>() };
        let term: gtk::Widget = unsafe { from_glib_none(term_ptr) };
        let (mut x, mut y) = (0.0, 0.0);
        let addr = if unsafe { vte_event_context_get_coordinates(context, &mut x, &mut y) != 0 } {
            link_at(&term, x, y)
        } else {
            None
        };
        let Some(address) = addr else {
            unsafe {
                vte_terminal_set_context_menu_model(
                    term_ptr,
                    base_menu.upcast_ref::<gio::MenuModel>().to_glib_none().0,
                );
            }
            return;
        };
        let menu = gio::Menu::new();
        let links = gio::Menu::new();
        let open_item = gio::MenuItem::new(Some("Открыть ссылку"), None);
        open_item.set_action_and_target_value(Some("link.open"), Some(&address.to_variant()));
        let copy_item = gio::MenuItem::new(Some("Копировать ссылку"), None);
        copy_item.set_action_and_target_value(Some("link.copy"), Some(&address.to_variant()));
        links.append_item(&open_item);
        links.append_item(&copy_item);
        menu.append_section(None, &links);
        menu.append_section(None, base_menu);
        unsafe {
            vte_terminal_set_context_menu_model(
                term_ptr,
                menu.upcast_ref::<gio::MenuModel>().to_glib_none().0,
            );
        }
    }
    unsafe extern "C" fn free_menu(data: *mut c_void, _: *mut glib::gobject_ffi::GClosure) {
        unsafe { drop(Box::from_raw(data.cast::<gio::Menu>())) };
    }
    unsafe {
        glib::gobject_ffi::g_signal_connect_data(
            terminal.as_ptr().cast(),
            c"setup-context-menu".as_ptr(),
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut VteTerminal, *const VteEventContext, *mut c_void),
                unsafe extern "C" fn(),
            >(setup_menu_trampoline)),
            Box::into_raw(Box::new(menu.clone())).cast(),
            Some(free_menu),
            0,
        );
    }
}

// --- Preferences dialog (replaces terminal_prefs_show in plume-terminal-settings.c) ---

struct Form {
    window: glib::WeakRef<gtk::Window>,
    pages: gtk::Stack,
    preview: gtk::Widget,
    error: gtk::Label,
    scheme: gtk::DropDown,
    foreground: gtk::ColorDialogButton,
    background: gtk::ColorDialogButton,
    cursor: gtk::ColorDialogButton,
    family: gtk::DropDown,
    size: gtk::SpinButton,
    padding: gtk::SpinButton,
    opacity: gtk::SpinButton,
    shape: gtk::DropDown,
    blink: gtk::Switch,
    bell: gtk::Switch,
    scrollbar: gtk::Switch,
    scrollback: gtk::SpinButton,
    scroll_output: gtk::Switch,
    shell: gtk::Entry,
    directory: gtk::Entry,
    inherit_directory: gtk::Switch,
    confirm_close: gtk::Switch,
    confirm_paste: gtk::Switch,
    custom_fg: Cell<gdk::RGBA>,
    custom_bg: Cell<gdk::RGBA>,
    custom_cursor: Cell<gdk::RGBA>,
    loading: Cell<bool>,
}

impl Form {
    fn set_colors(&self, prefs: &Prefs) {
        self.foreground.set_rgba(&prefs.foreground);
        self.background.set_rgba(&prefs.background);
        self.cursor.set_rgba(&prefs.cursor);
    }

    fn values(&self) -> Prefs {
        let family = self
            .family
            .selected_item()
            .and_downcast::<gtk::StringObject>()
            .map(|o| o.string().to_string())
            .unwrap_or_else(|| "Monospace".to_owned());
        Prefs {
            family,
            scheme: self.scheme.selected() as usize,
            foreground: self.foreground.rgba(),
            background: self.background.rgba(),
            cursor: self.cursor.rgba(),
            size: self.size.value_as_int(),
            padding: self.padding.value_as_int(),
            opacity: self.opacity.value_as_int(),
            scrollback: self.scrollback.value_as_int(),
            shape: self.shape.selected() as usize,
            blink: self.blink.is_active(),
            bell: self.bell.is_active(),
            scrollbar: self.scrollbar.is_active(),
            scroll_output: self.scroll_output.is_active(),
            inherit_directory: self.inherit_directory.is_active(),
            confirm_close: self.confirm_close.is_active(),
            confirm_paste: self.confirm_paste.is_active(),
            shell: self.shell.text().trim().to_owned(),
            directory: self.directory.text().trim().to_owned(),
        }
    }

    fn refresh_preview(&self, from_color: bool) {
        if self.loading.get() {
            return;
        }
        self.loading.set(true);
        if from_color {
            self.scheme.set_selected(SCHEME_CUSTOM as u32);
        }
        let mut prefs = self.values();
        if from_color {
            self.custom_fg.set(prefs.foreground);
            self.custom_bg.set(prefs.background);
            self.custom_cursor.set(prefs.cursor);
        } else if prefs.scheme == SCHEME_CUSTOM {
            prefs.foreground = self.custom_fg.get();
            prefs.background = self.custom_bg.get();
            prefs.cursor = self.custom_cursor.get();
        }
        apply_scheme(&mut prefs);
        self.set_colors(&prefs);
        apply_vte_prefs(&prefs, &self.preview);
        self.loading.set(false);
    }

    fn fill(&self, prefs: &Prefs) {
        self.loading.set(true);
        self.custom_fg.set(prefs.foreground);
        self.custom_bg.set(prefs.background);
        self.custom_cursor.set(prefs.cursor);
        let mut selected = None;
        if let Some(names) = self.family.model().and_downcast::<gtk::StringList>() {
            for i in 0..names.n_items() {
                if names
                    .string(i)
                    .is_some_and(|s| s.eq_ignore_ascii_case(&prefs.family))
                {
                    selected = Some(i);
                }
            }
            if selected.is_none() && !prefs.family.is_empty() {
                names.append(&prefs.family);
                selected = Some(names.n_items().saturating_sub(1));
            }
        }
        self.family.set_selected(selected.unwrap_or(0));
        self.scheme.set_selected(prefs.scheme as u32);
        self.set_colors(prefs);
        self.size.set_value(f64::from(prefs.size));
        self.padding.set_value(f64::from(prefs.padding));
        self.opacity.set_value(f64::from(prefs.opacity));
        self.scrollback.set_value(f64::from(prefs.scrollback));
        self.shape.set_selected(prefs.shape as u32);
        self.blink.set_active(prefs.blink);
        self.bell.set_active(prefs.bell);
        self.scrollbar.set_active(prefs.scrollbar);
        self.scroll_output.set_active(prefs.scroll_output);
        self.inherit_directory.set_active(prefs.inherit_directory);
        self.confirm_close.set_active(prefs.confirm_close);
        self.confirm_paste.set_active(prefs.confirm_paste);
        self.shell.set_text(&prefs.shell);
        self.directory.set_text(&prefs.directory);
        self.error.set_visible(false);
        apply_vte_prefs(prefs, &self.preview);
        self.loading.set(false);
    }

    fn save(&self) {
        let prefs = self.values();
        let message: Option<String> = if !prefs.shell.is_empty() && {
            let p = Path::new(&prefs.shell);
            !p.is_absolute()
                || !p.is_file()
                || rustix::fs::access(p, rustix::fs::Access::EXEC_OK).is_err()
        } {
            self.pages.set_visible_child_name("startup");
            self.shell.grab_focus();
            Some("Укажите полный путь к исполняемому файлу оболочки.".to_owned())
        } else if !prefs.directory.is_empty() && {
            let p = Path::new(&prefs.directory);
            !p.is_absolute() || !p.is_dir()
        } {
            self.pages.set_visible_child_name("startup");
            self.directory.grab_focus();
            Some("Укажите полный путь к существующей папке.".to_owned())
        } else if prefs.background == prefs.foreground {
            self.pages.set_visible_child_name("appearance");
            Some("Выберите разные цвета для текста и фона.".to_owned())
        } else if let Err(err) = save_prefs(&prefs) {
            Some(err.message().to_owned())
        } else {
            if let Some(win) = self.window.upgrade() {
                win.destroy();
            }
            return;
        };

        if let Some(msg) = message {
            self.error.set_text(&msg);
            self.error.set_visible(true);
        }
    }
}

fn add_page(stack: &gtk::Stack, name: &str, title: &str) -> gtk::Box {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    page.add_css_class("terminal-options");
    stack.add_titled(&page, Some(name), title);
    page
}

fn add_row<W: IsA<gtk::Widget>>(bx: &gtk::Box, name: &str, control: W) -> W {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("terminal-row");
    let lbl = label(name, "");
    lbl.set_hexpand(true);
    lbl.set_wrap(true);
    lbl.set_mnemonic_widget(Some(&control));
    control.set_valign(gtk::Align::Center);
    row.append(&lbl);
    row.append(&control);
    bx.append(&row);
    control
}

fn path_entry(bx: &gtk::Box, title: &str, hint: &str) -> gtk::Entry {
    let field = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let lbl = label(title, "plume-title");
    let entry = gtk::Entry::new();
    lbl.set_mnemonic_widget(Some(&entry));
    entry.set_placeholder_text(Some(hint));
    field.append(&lbl);
    field.append(&entry);
    bx.append(&field);
    entry
}

fn color_button(bx: &gtk::Box, name: &str) -> gtk::ColorDialogButton {
    let dialog = gtk::ColorDialog::new();
    dialog.set_title(name);
    dialog.set_with_alpha(false);
    let button = gtk::ColorDialogButton::new(Some(dialog));
    button.set_tooltip_text(Some(name));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    bx.append(&button);
    button
}

fn font_list() -> gtk::DropDown {
    let names = gtk::StringList::new(&["Monospace"]);
    let map = ui::default_font_map();
    for family in map.list_families() {
        let name = family.name();
        if family.is_monospace() && !name.eq_ignore_ascii_case("Monospace") {
            names.append(&name);
        }
    }
    let list = gtk::DropDown::new(Some(names), gtk::Expression::NONE);
    list.set_enable_search(true);
    list
}

pub fn show_prefs(app: &gtk::Application, parent: Option<&gtk::ApplicationWindow>) {
    assert!(gtk::is_initialized_main_thread());
    let title = "Настройки терминала";
    let window: gtk::Window = if let Some(parent) = parent {
        ui::dialog_window(parent, title, 520, 576)
    } else {
        let win = ui::app_window(app);
        win.set_title(Some(title));
        win.set_default_size(520, 576);
        win.set_titlebar(Some(&ui::header_bar()));
        win.upcast()
    };

    let keys = gtk::EventControllerKey::new();
    let win_esc = window.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            win_esc.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);

    let bx = gtk::Box::new(gtk::Orientation::Vertical, 12);
    bx.add_css_class("terminal-form");
    window.set_child(Some(&bx));

    let preview: gtk::Widget = unsafe { from_glib_none(vte_terminal_new()) };
    unsafe {
        let ptr = preview.to_glib_none().0;
        vte_terminal_set_size(ptr, 24, 3);
        vte_terminal_set_input_enabled(ptr, 0);
        vte_terminal_feed(
            ptr,
            c"\x1b[32mplume\x1b[0m \x1b[34m~/plume\x1b[0m $ ls\r\nassets  config  rust\r\n\x1b[32mplume\x1b[0m \x1b[34m~/plume\x1b[0m $ "
                .as_ptr(),
            -1,
        );
    }
    preview.set_focusable(false);
    preview.add_css_class("terminal-preview");
    bx.append(&preview);

    let pages = gtk::Stack::new();
    pages.add_css_class("ps-page");
    let switcher = gtk::StackSwitcher::new();
    switcher.set_stack(Some(&pages));
    switcher.set_halign(gtk::Align::Center);
    bx.append(&switcher);

    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&pages));
    bx.append(&scroll);

    let app_page = add_page(&pages, "appearance", "Оформление");
    let scheme = add_row(
        &app_page,
        "Цветовая схема",
        gtk::DropDown::from_strings(&["Как в Plume", "Тёмная", "Светлая", "Океан", "Бумага", "Своя"]),
    );
    let colors = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let foreground = color_button(&colors, "Цвет текста");
    let background = color_button(&colors, "Цвет фона");
    let cursor = color_button(&colors, "Цвет курсора");
    add_row(&app_page, "Текст, фон и курсор", colors);
    let family = add_row(&app_page, "Шрифт", font_list());
    let size = add_row(&app_page, "Размер шрифта, пт", gtk::SpinButton::with_range(6.0, 48.0, 1.0));
    let padding = add_row(&app_page, "Отступы, пкс", gtk::SpinButton::with_range(0.0, 48.0, 1.0));
    let opacity = add_row(&app_page, "Непрозрачность фона, %", gtk::SpinButton::with_range(50.0, 100.0, 1.0));

    let beh_page = add_page(&pages, "behavior", "Поведение");
    let shape = add_row(
        &beh_page,
        "Форма курсора",
        gtk::DropDown::from_strings(&["Блок", "Вертикальная черта", "Подчёркивание"]),
    );
    let blink = add_row(&beh_page, "Мигание курсора", gtk::Switch::new());
    let scrollback = add_row(
        &beh_page,
        "Строк в истории",
        gtk::SpinButton::with_range(0.0, 1_000_000.0, 100.0),
    );
    let scrollbar = add_row(&beh_page, "Полоса прокрутки", gtk::Switch::new());
    let scroll_output = add_row(&beh_page, "Прокручивать при новом выводе", gtk::Switch::new());
    let bell = add_row(&beh_page, "Звуковой сигнал", gtk::Switch::new());
    let confirm_close = add_row(&beh_page, "Спрашивать перед закрытием вкладки с активной задачей", gtk::Switch::new());
    let confirm_paste = add_row(&beh_page, "Спрашивать перед вставкой нескольких строк", gtk::Switch::new());

    let start_page = add_page(&pages, "startup", "Запуск");
    let shell = path_entry(&start_page, "Оболочка", "Системная оболочка");
    let home_str = glib::home_dir().to_string_lossy().into_owned();
    let directory = path_entry(&start_page, "Начальная папка", &home_str);
    let inherit_directory = add_row(
        &start_page,
        "Открывать вкладки в текущей папке",
        gtk::Switch::new(),
    );
    let hint = label(
        "Укажите полные пути или оставьте поля пустыми для системной оболочки и домашней папки. \
         Настройки действуют для новых сеансов.",
        "plume-muted",
    );
    hint.set_wrap(true);
    start_page.append(&hint);

    let error = label("", "error");
    error.set_wrap(true);
    bx.append(&error);

    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let reset = gtk::Button::with_label("По умолчанию");
    reset.add_css_class("plume-action");
    reset.set_halign(gtk::Align::Start);
    reset.set_hexpand(true);
    let cancel = gtk::Button::with_label("Отмена");
    cancel.add_css_class("ps-btn");
    let save = gtk::Button::with_label("Сохранить");
    save.add_css_class("ps-btn-primary");
    actions.append(&reset);
    actions.append(&cancel);
    actions.append(&save);
    bx.append(&actions);

    let win_weak = glib::WeakRef::new();
    win_weak.set(Some(&window));
    let form = Rc::new(Form {
        window: win_weak,
        pages,
        preview,
        error,
        scheme: scheme.clone(),
        foreground: foreground.clone(),
        background: background.clone(),
        cursor: cursor.clone(),
        family: family.clone(),
        size: size.clone(),
        padding,
        opacity: opacity.clone(),
        shape: shape.clone(),
        blink: blink.clone(),
        bell,
        scrollbar,
        scrollback,
        scroll_output,
        shell,
        directory,
        inherit_directory,
        confirm_close,
        confirm_paste,
        custom_fg: Cell::new(gdk::RGBA::WHITE),
        custom_bg: Cell::new(gdk::RGBA::BLACK),
        custom_cursor: Cell::new(gdk::RGBA::WHITE),
        loading: Cell::new(false),
    });

    macro_rules! on_preview {
        ($widget:expr, $method:ident, $is_color:expr) => {{
            let f = Rc::downgrade(&form);
            $widget.$method(move |_| {
                if let Some(f) = f.upgrade() {
                    f.refresh_preview($is_color);
                }
            });
        }};
    }
    on_preview!(scheme, connect_selected_notify, false);
    on_preview!(family, connect_selected_notify, false);
    on_preview!(size, connect_value_notify, false);
    on_preview!(opacity, connect_value_notify, false);
    on_preview!(foreground, connect_rgba_notify, true);
    on_preview!(background, connect_rgba_notify, true);
    on_preview!(cursor, connect_rgba_notify, true);
    on_preview!(shape, connect_selected_notify, false);
    on_preview!(blink, connect_active_notify, false);

    let f_reset = Rc::downgrade(&form);
    reset.connect_clicked(move |_| {
        if let Some(f_reset) = f_reset.upgrade() {
            let empty = glib::KeyFile::new();
            f_reset.fill(&read_prefs(&empty));
        }
    });
    let win_cancel = window.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(win) = win_cancel.upgrade() {
            win.destroy();
        }
    });
    let f_save = Rc::downgrade(&form);
    save.connect_clicked(move |_| {
        if let Some(f_save) = f_save.upgrade() {
            f_save.save();
        }
    });

    let file = glib::KeyFile::new();
    let _ = file.load_from_file(settings_path(), glib::KeyFileFlags::NONE);
    let prefs = read_prefs(&file);
    form.fill(&prefs);
    let mut cfg = form.custom_fg.get();
    let mut cbg = form.custom_bg.get();
    let mut ccur = form.custom_cursor.get();
    load_color(&file, "foreground", &mut cfg);
    load_color(&file, "background", &mut cbg);
    load_color(&file, "cursor", &mut ccur);
    form.custom_fg.set(cfg);
    form.custom_bg.set(cbg);
    form.custom_cursor.set(ccur);

    unsafe { window.set_data("terminal-form", form) };
    window.connect_destroy(|win| {
        unsafe {
            let _ = win.steal_data::<Rc<Form>>("terminal-form");
        }
    });
    window.present();
}

// --- Public VTE widget helpers (preserving exact API for `plume-terminal.rs`) ---

pub fn new_widget(menu: &gio::Menu) -> gtk::Widget {
    assert!(gtk::is_initialized_main_thread());
    let widget: gtk::Widget = unsafe { from_glib_none(vte_terminal_new()) };
    unsafe {
        let ptr = widget.to_glib_none().0;
        vte_terminal_set_scroll_unit_is_pixels(ptr, 1);
        vte_terminal_search_set_wrap_around(ptr, 1);
    }
    init_input(&widget, menu);
    widget
}

pub fn user_shell() -> Option<String> {
    unsafe { from_glib_full(vte_get_user_shell()) }
}

pub fn font_scale(terminal: &gtk::Widget) -> f64 {
    unsafe { vte_terminal_get_font_scale(terminal.to_glib_none().0) }
}

pub fn set_font_scale(terminal: &gtk::Widget, scale: f64) {
    unsafe { vte_terminal_set_font_scale(terminal.to_glib_none().0, scale) };
}

pub fn copy(terminal: &gtk::Widget) {
    let ptr = terminal.to_glib_none().0;
    unsafe {
        if vte_terminal_get_has_selection(ptr) != 0 {
            vte_terminal_copy_clipboard_format(ptr, VTE_FORMAT_TEXT);
        }
    }
}

pub fn paste(terminal: &gtk::Widget) {
    unsafe { vte_terminal_paste_clipboard(terminal.to_glib_none().0) };
}

pub fn select_all(terminal: &gtk::Widget) {
    unsafe { vte_terminal_select_all(terminal.to_glib_none().0) };
}

pub fn feed(terminal: &gtk::Widget, text: &str) {
    unsafe { vte_terminal_feed(terminal.to_glib_none().0, text.to_glib_none().0, -1) };
}

pub fn set_input_enabled(terminal: &gtk::Widget, enabled: bool) {
    unsafe { vte_terminal_set_input_enabled(terminal.to_glib_none().0, enabled.into()) };
}

pub fn search_clear(terminal: &gtk::Widget) {
    unsafe {
        vte_terminal_search_set_regex(terminal.to_glib_none().0, ptr::null_mut(), 0);
        let _ = terminal.steal_data::<String>("plume-search-query");
    }
}

pub fn search(terminal: &gtk::Widget, text: &str, backwards: bool) -> bool {
    let ptr = terminal.to_glib_none().0;
    if text.is_empty() {
        search_clear(terminal);
        return false;
    }
    unsafe {
        let same = terminal
            .data::<String>("plume-search-query")
            .is_some_and(|p| p.as_ref().as_str() == text);
        if !same || vte_terminal_search_get_regex(ptr).is_null() {
            let escaped = glib::Regex::escape_string(text);
            let regex = vte_regex_new_for_search(
                escaped.to_glib_none().0,
                -1,
                VTE_REGEX_FLAGS_DEFAULT | PCRE2_MULTILINE | PCRE2_CASELESS,
                ptr::null_mut(),
            );
            if regex.is_null() {
                return false;
            }
            vte_terminal_search_set_regex(ptr, regex, 0);
            vte_regex_unref(regex);
            terminal.set_data("plume-search-query", text.to_owned());
        }
        let found = if backwards {
            vte_terminal_search_find_previous(ptr)
        } else {
            vte_terminal_search_find_next(ptr)
        };
        found != 0
    }
}

pub fn is_busy(terminal: &gtk::Widget, pid: i32, is_command: bool) -> bool {
    if pid <= 0 {
        return false;
    }
    if is_command {
        return true;
    }
    let pty = unsafe { vte_terminal_get_pty(terminal.to_glib_none().0) };
    let foreground = if !pty.is_null() {
        unsafe { tcgetpgrp(vte_pty_get_fd(pty)) }
    } else {
        -1
    };
    foreground > 0 && foreground != pid
}

pub fn connect_exit(terminal: &gtk::Widget, callback: impl Fn(i32) + 'static) {
    terminal.connect_local("child-exited", false, move |values| {
        let status = values.get(1).and_then(|v| v.get::<i32>().ok()).unwrap_or(0);
        let code = if (status & 0x7f) == 0 {
            (status >> 8) & 0xff
        } else {
            128 + (status & 0x7f)
        };
        callback(code);
        None
    });
}

pub fn connect_title(terminal: &gtk::Widget, callback: impl Fn(&str) + 'static) {
    let term = terminal.downgrade();
    let cb = Rc::new(callback);
    terminal.connect_local("termprop-changed::xterm.title", false, move |values| {
        let term_obj = term.upgrade()?;
        let prop = values
            .get(1)
            .and_then(|v| v.get::<String>().ok())
            .unwrap_or_else(|| "xterm.title".to_owned());
        // Per VTE docs, only `vte_terminal_get_termprop_*` may be called inside `termprop-changed`.
        let ptr = unsafe {
            vte_terminal_get_termprop_string(
                term_obj.to_glib_none().0,
                prop.to_glib_none().0,
                ptr::null_mut(),
            )
        };
        let title = if ptr.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(ptr) }
                .to_str()
                .unwrap_or("")
                .to_owned()
        };
        let term_idle = term.clone();
        let cb_idle = cb.clone();
        glib::idle_add_local_once(move || {
            if term_idle.upgrade().is_some_and(|w| w.root().is_some()) {
                cb_idle(&title);
            }
        });
        None
    });
}

pub fn spawn(
    terminal: &gtk::Widget,
    directory: &CString,
    argv: &[CString],
    callback: impl FnOnce(Result<i32, String>) + 'static,
) {
    type Cb = Box<dyn FnOnce(Result<i32, String>)>;
    unsafe extern "C" fn spawn_trampoline(
        terminal: *mut VteTerminal,
        pid: glib::ffi::GPid,
        error: *mut glib::ffi::GError,
        user_data: *mut c_void,
    ) {
        let cb = unsafe { *Box::from_raw(user_data.cast::<Cb>()) };
        if !terminal.is_null() {
            let widget: gtk::Widget = unsafe { from_glib_none(terminal) };
            if widget.root().is_some() {
                let result = if error.is_null() {
                    Ok(pid)
                } else {
                    let msg = unsafe { CStr::from_ptr((*error).message) }
                        .to_string_lossy()
                        .into_owned();
                    Err(msg)
                };
                cb(result);
            }
        }
    }

    if argv.is_empty() {
        callback(Err("Не указана команда для запуска".to_owned()));
        return;
    }
    let mut ptrs: Vec<*const c_char> = argv.iter().map(|s| s.as_ptr()).collect();
    ptrs.push(ptr::null());
    let data: Box<Cb> = Box::new(Box::new(callback));
    unsafe {
        vte_terminal_spawn_async(
            terminal.to_glib_none().0,
            VTE_PTY_DEFAULT,
            directory.as_ptr(),
            ptrs.as_ptr(),
            ptr::null(),
            G_SPAWN_SEARCH_PATH,
            ptr::null(),
            ptr::null_mut(),
            ptr::null(),
            -1,
            ptr::null_mut(),
            Some(spawn_trampoline),
            Box::into_raw(data).cast(),
        );
    }
}
