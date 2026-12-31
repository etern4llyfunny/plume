#![forbid(unsafe_code)]

mod appearance;
mod desktop;
mod devices;
mod input;
mod model;
mod panel_editor;
mod shape_editor;
mod system;
mod wallpaper_editor;
mod widgets;

use gtk::{Orientation, PolicyType, gdk, gio, glib, pango, prelude::*};
use model::{ACCENT_PRESETS, load_theme_state};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ffi::CString,
    rc::Rc,
};

struct PageDef {
    id: &'static str,
    title: &'static str,
    icon: &'static str,
    keywords: &'static str,
    new_group: bool,
    build: fn(&Rc<SettingsApp>) -> gtk::Widget,
    refresh: Option<fn(&Rc<SettingsApp>)>,
}

const PAGES: &[PageDef] = &[
    PageDef {
        id: "appearance",
        title: "Внешний вид",
        icon: "preferences-desktop-appearance-symbolic",
        keywords: "тема темная тёмная светлая акцент цвет шрифт гарнитура текст панель док конструктор модули цп часы обои фон видео гиф gif анимация живые плейлист размытие значки прозрачность waybar озу память ram логотип logo ouvert окна окно форма скругление углы маска рисовать css стиль liquid glass apple macos sequoia tahoe material you m3 google one ui samsung nothing fluent windows 11",
        new_group: false,
        build: |app| appearance::build_appearance_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "multitasking",
        title: "Окна и рабочие столы",
        icon: "preferences-desktop-multitasking-symbolic",
        keywords: "многозадачность рабочий стол горячие клавиши сочетания обзор комбинации super",
        new_group: false,
        build: |app| desktop::build_multitasking_page(app).upcast(),
        refresh: Some(desktop::refresh_workspaces),
    },
    PageDef {
        id: "notifications",
        title: "Уведомления",
        icon: "preferences-system-notifications-symbolic",
        keywords: "не беспокоить баннеры сообщения календарь mako",
        new_group: false,
        build: |app| desktop::build_notifications_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "applications",
        title: "Приложения",
        icon: "view-app-grid-symbolic",
        keywords: "программы по умолчанию браузер автозапуск старт mime терминал консоль оболочка terminal",
        new_group: false,
        build: |app| desktop::build_applications_page(app).upcast(),
        refresh: Some(desktop::refresh_applications),
    },
    PageDef {
        id: "search",
        title: "Поиск приложений",
        icon: "system-search-symbolic",
        keywords: "меню лаунчер команды описания super d",
        new_group: false,
        build: |app| desktop::build_search_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "wifi",
        title: "Wi-Fi",
        icon: "network-wireless-symbolic",
        keywords: "беспроводная сеть роутер интернет пароль ssid вайфай вай фай",
        new_group: true,
        build: |app| devices::build_wifi_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "network",
        title: "Сеть",
        icon: "network-wired-symbolic",
        keywords: "интернет ethernet кабель проводная vpn ip dns подключение",
        new_group: false,
        build: |app| devices::build_network_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "bluetooth",
        title: "Bluetooth",
        icon: "bluetooth-symbolic",
        keywords: "блютуз наушники гарнитура колонка геймпад адаптер",
        new_group: false,
        build: |app| devices::build_bluetooth_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "displays",
        title: "Дисплеи",
        icon: "video-display-symbolic",
        keywords: "экран монитор разрешение герцовка частота масштаб ориентация поворот расположение",
        new_group: true,
        build: devices::build_displays_page,
        refresh: Some(devices::refresh_displays),
    },
    PageDef {
        id: "sound",
        title: "Звук",
        icon: "audio-volume-high-symbolic",
        keywords: "аудио громкость колонки наушники микрофон микшер pipewire",
        new_group: false,
        build: |app| devices::build_sound_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "power",
        title: "Питание",
        icon: "gnome-power-manager-symbolic",
        keywords: "батарея аккумулятор заряд энергопотребление производительность",
        new_group: false,
        build: |app| devices::build_power_page(app).upcast(),
        refresh: Some(devices::refresh_power),
    },
    PageDef {
        id: "keyboard",
        title: "Клавиатура",
        icon: "input-keyboard-symbolic",
        keywords: "раскладка язык ввода переключение alt shift",
        new_group: false,
        build: |app| input::build_keyboard_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "mouse",
        title: "Мышь и тачпад",
        icon: "input-mouse-symbolic",
        keywords: "сенсорная панель курсор скорость прокрутка скролл касание",
        new_group: false,
        build: |app| input::build_mouse_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "color",
        title: "Ночной свет",
        icon: "weather-clear-night-symbolic",
        keywords: "управление цветом теплые цвета температура синий фильтр gammastep",
        new_group: false,
        build: |app| devices::build_color_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "printers",
        title: "Принтеры",
        icon: "printer-symbolic",
        keywords: "печать cups ipp сканер",
        new_group: false,
        build: |app| devices::build_printers_page(app).upcast(),
        refresh: Some(devices::refresh_printers),
    },
    PageDef {
        id: "accessibility",
        title: "Доступность",
        icon: "preferences-desktop-accessibility-symbolic",
        keywords: "специальные возможности крупный текст шрифт анимации размер курсора указателя",
        new_group: true,
        build: |app| input::build_accessibility_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "wellbeing",
        title: "Перерывы",
        icon: "alarm-symbolic",
        keywords: "благополучие отдых глаза таймер напоминания",
        new_group: false,
        build: |app| desktop::build_wellbeing_page(app).upcast(),
        refresh: Some(desktop::refresh_wellbeing_status),
    },
    PageDef {
        id: "privacy",
        title: "Конфиденциальность",
        icon: "preferences-system-privacy-symbolic",
        keywords: "блокировка экрана сон пароль микрофон приватность безопасность история буфер обмена",
        new_group: false,
        build: |app| desktop::build_privacy_page(app).upcast(),
        refresh: None,
    },
    PageDef {
        id: "system",
        title: "О системе",
        icon: "preferences-system-details-symbolic",
        keywords: "версия ядро дистрибутив обновления pacman plume",
        new_group: false,
        build: |app| system::build_system_page(app).upcast(),
        refresh: Some(system::refresh_system_info),
    },
];

pub struct SettingsApp {
    pub window: RefCell<Option<gtk::ApplicationWindow>>,
    pub stack: RefCell<Option<gtk::Stack>>,
    pub nav: RefCell<Option<gtk::ListBox>>,
    pub search: RefCell<Option<gtk::SearchEntry>>,
    pub sidebar: RefCell<Option<gtk::Box>>,
    pub nav_menu: RefCell<Option<gtk::MenuButton>>,
    compact: Cell<bool>,
    initial_page: Cell<usize>,
    words: RefCell<Vec<String>>,
    row_pages: RefCell<HashMap<gtk::ListBoxRow, usize>>,
    row_keywords: RefCell<HashMap<gtk::ListBoxRow, String>>,

    // Внешний вид
    pub style: RefCell<String>,
    pub dynamic_wallpaper: Cell<bool>,
    pub style_loading: Cell<bool>,
    pub style_cards: RefCell<Vec<gtk::ToggleButton>>,
    pub style_previews: RefCell<Vec<gtk::DrawingArea>>,
    pub dynamic_wall_row: RefCell<Option<gtk::Box>>,
    pub dynamic_wall_switch: RefCell<Option<gtk::Switch>>,
    pub mode: RefCell<String>,
    pub accent: RefCell<String>,
    pub tint: RefCell<String>,
    pub cur_wall: RefCell<Option<String>>,
    pub btn_dark: RefCell<Option<gtk::ToggleButton>>,
    pub btn_light: RefCell<Option<gtk::ToggleButton>>,
    pub btn_purple: RefCell<Option<gtk::ToggleButton>>,
    pub btn_custom: RefCell<Option<gtk::ToggleButton>>,
    pub tint_row: RefCell<Option<gtk::Box>>,
    pub tint_btn: RefCell<Option<gtk::Button>>,
    pub tint_css: RefCell<Option<gtk::CssProvider>>,
    pub swatch_btns: RefCell<[Option<gtk::Button>; 6]>,
    pub custom_swatch: RefCell<Option<gtk::Button>>,
    pub apply_panel: RefCell<Option<gtk::Button>>,
    pub wall_pic: RefCell<Option<gtk::Picture>>,
    pub wall_path_lbl: RefCell<Option<gtk::Label>>,
    pub profiles_flow: RefCell<Option<gtk::FlowBox>>,
    pub profile_entry: RefCell<Option<gtk::Entry>>,
    pub panel_position: RefCell<Option<gtk::DropDown>>,
    pub panel_logo: RefCell<Option<gtk::DropDown>>,
    pub panel_logo_preview: RefCell<Option<gtk::Image>>,
    pub panel_logo_file: RefCell<Option<String>>,
    pub panel_logo_file_label: RefCell<Option<gtk::Label>>,
    pub panel_logo_custom_row: RefCell<Option<gtk::Box>>,
    pub panel_scale: RefCell<Option<gtk::Scale>>,
    pub panel_opacity: RefCell<Option<gtk::Scale>>,
    pub panel_memory: RefCell<Option<gtk::Switch>>,
    pub dock_enabled: RefCell<Option<gtk::Switch>>,
    pub dock_position: RefCell<Option<gtk::DropDown>>,
    pub dock_shape: RefCell<Option<gtk::DropDown>>,
    pub dock_radius_row: RefCell<Option<gtk::Box>>,
    pub dock_radius: RefCell<Option<gtk::Scale>>,
    pub dock_margin_row: RefCell<Option<gtk::Box>>,
    pub dock_margin: RefCell<Option<gtk::Scale>>,
    pub dock_autohide: RefCell<Option<gtk::Switch>>,
    pub dock_icon_size: RefCell<Option<gtk::Scale>>,
    pub dock_opacity: RefCell<Option<gtk::Scale>>,
    pub taskbar_when_dock_hidden: RefCell<Option<gtk::Switch>>,
    pub launcher_scale: RefCell<Option<gtk::Scale>>,
    pub launcher_opacity: RefCell<Option<gtk::Scale>>,
    pub popup_mode_switch: RefCell<Option<gtk::Switch>>,
    pub popup_scale: RefCell<Option<gtk::Scale>>,
    pub popup_opacity: RefCell<Option<gtk::Scale>>,
    pub popup_scales: RefCell<[Option<gtk::Scale>; 4]>,
    pub popup_opacities: RefCell<[Option<gtk::Scale>; 4]>,
    pub panel_status_label: RefCell<Option<gtk::Label>>,

    // Окна
    pub win_active_opacity: RefCell<Option<gtk::Scale>>,
    pub win_inactive_opacity: RefCell<Option<gtk::Scale>>,
    pub win_shape_sharp: RefCell<Option<gtk::ToggleButton>>,
    pub win_shape_rounded: RefCell<Option<gtk::ToggleButton>>,
    pub win_shape_custom: RefCell<Option<gtk::ToggleButton>>,
    pub win_radius_row: RefCell<Option<gtk::Box>>,
    pub win_radius_scale: RefCell<Option<gtk::Scale>>,
    pub win_custom_row: RefCell<Option<gtk::Box>>,
    pub win_mask_preview: RefCell<Option<gtk::Picture>>,
    pub win_mask_rev: Cell<i64>,
    pub win_status_label: RefCell<Option<gtk::Label>>,
    pub win_loading: Cell<bool>,
    pub win_timeout: Cell<Option<glib::SourceId>>,

    // Клавиатура
    pub layouts: RefCell<Vec<String>>,
    pub addable_codes: RefCell<Vec<String>>,
    pub kbd_list: RefCell<Option<gtk::ListBox>>,
    pub dd_add_layout: RefCell<Option<gtk::DropDown>>,
    pub btn_add_layout: RefCell<Option<gtk::Button>>,
    pub dd_toggle: RefCell<Option<gtk::DropDown>>,
    pub kbd_status_lbl: RefCell<Option<gtk::Label>>,
    pub loading: Cell<bool>,

    // Дисплеи
    pub displays: RefCell<Option<gtk::Widget>>,

    // Питание
    pub power_status_label: RefCell<Option<gtk::Label>>,
    pub power_profile_label: RefCell<Option<gtk::Label>>,
    pub power_profile_buttons: RefCell<[Option<gtk::Button>; 3]>,
    pub power_pending: Cell<bool>,

    // Многозадачность
    pub workspace_buttons: RefCell<[Option<gtk::Button>; 5]>,
    pub workspace_status_label: RefCell<Option<gtk::Label>>,
    pub workspace_pending: Cell<bool>,

    // Приложения
    pub default_app_labels: RefCell<[Option<gtk::Label>; 6]>,
    pub autostart_status_label: RefCell<Option<gtk::Label>>,
    pub autostart_list: RefCell<Option<gtk::Box>>,

    // Поиск
    pub search_descriptions_switch: RefCell<Option<gtk::Switch>>,
    pub search_commands_switch: RefCell<Option<gtk::Switch>>,
    pub search_loading: Cell<bool>,

    // Благополучие
    pub wellbeing_switch: RefCell<Option<gtk::Switch>>,
    pub wellbeing_interval: RefCell<Option<gtk::DropDown>>,
    pub wellbeing_status_label: RefCell<Option<gtk::Label>>,
    pub wellbeing_loading: Cell<bool>,

    // Мышь и тачпад
    pub mouse_speed_scale: RefCell<Option<gtk::Scale>>,
    pub mouse_scroll_scale: RefCell<Option<gtk::Scale>>,
    pub touchpad_speed_scale: RefCell<Option<gtk::Scale>>,
    pub touchpad_scroll_scale: RefCell<Option<gtk::Scale>>,
    pub natural_scroll_switch: RefCell<Option<gtk::Switch>>,
    pub tap_to_click_switch: RefCell<Option<gtk::Switch>>,
    pub disable_while_typing_switch: RefCell<Option<gtk::Switch>>,
    pub mouse_status_label: RefCell<Option<gtk::Label>>,
    pub mouse_loading: Cell<bool>,

    // Управление цветом
    pub color_warm_switch: RefCell<Option<gtk::Switch>>,
    pub color_temperature_scale: RefCell<Option<gtk::Scale>>,
    pub color_status_label: RefCell<Option<gtk::Label>>,
    pub color_loading: Cell<bool>,
    pub color_timeout: Cell<Option<glib::SourceId>>,

    // Принтеры
    pub printers_list: RefCell<Option<gtk::Box>>,
    pub printers_status_label: RefCell<Option<gtk::Label>>,
    pub printers_enable_button: RefCell<Option<gtk::Button>>,
    pub printers_add_button: RefCell<Option<gtk::Button>>,

    // Специальные возможности
    pub access_large_text_switch: RefCell<Option<gtk::Switch>>,
    pub access_reduce_motion_switch: RefCell<Option<gtk::Switch>>,
    pub access_cursor_size_scale: RefCell<Option<gtk::Scale>>,
    pub access_status_label: RefCell<Option<gtk::Label>>,
    pub access_loading: Cell<bool>,

    // Конфиденциальность
    pub privacy_lock_switch: RefCell<Option<gtk::Switch>>,
    pub privacy_lock_delay: RefCell<Option<gtk::DropDown>>,
    pub privacy_lock_sleep: RefCell<Option<gtk::Switch>>,
    pub privacy_microphone_switch: RefCell<Option<gtk::Switch>>,
    pub privacy_clipboard_switch: RefCell<Option<gtk::Switch>>,
    pub privacy_status_label: RefCell<Option<gtk::Label>>,
    pub privacy_loading: Cell<bool>,

    // Система
    pub about_logo: RefCell<Option<gtk::Image>>,
    pub system_kernel_label: RefCell<Option<gtk::Label>>,
    pub system_compositor_label: RefCell<Option<gtk::Label>>,
    pub system_components_label: RefCell<Option<gtk::Label>>,
    pub system_updates_label: RefCell<Option<gtk::Label>>,
    pub system_updates_list: RefCell<Option<gtk::Box>>,
    pub system_updates_button: RefCell<Option<gtk::Button>>,
    pub system_install_button: RefCell<Option<gtk::Button>>,
    pub system_cancel_button: RefCell<Option<gtk::Button>>,
    pub system_results: RefCell<Option<gtk::ScrolledWindow>>,
    pub system_process: RefCell<Option<gio::Subprocess>>,
    pub system_updates_running: Cell<bool>,
    pub system_updates_cancelled: Cell<bool>,
    pub system_updates_timed_out: Cell<bool>,
    pub system_check_timeout: Cell<Option<glib::SourceId>>,
    pub system_installing: Cell<bool>,

    pub input_timeout: Cell<Option<glib::SourceId>>,
    pub input_status: RefCell<Option<gtk::Label>>,
    pub input_typography: Cell<bool>,
    pub capturing_shortcut: Cell<bool>,
}

impl SettingsApp {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            window: RefCell::new(None),
            stack: RefCell::new(None),
            nav: RefCell::new(None),
            search: RefCell::new(None),
            sidebar: RefCell::new(None),
            nav_menu: RefCell::new(None),
            compact: Cell::new(false),
            initial_page: Cell::new(0),
            words: RefCell::new(Vec::new()),
            row_pages: RefCell::new(HashMap::new()),
            row_keywords: RefCell::new(HashMap::new()),
            style: RefCell::new("plume".to_owned()),
            dynamic_wallpaper: Cell::new(true),
            style_loading: Cell::new(false),
            style_cards: RefCell::new(Vec::new()),
            style_previews: RefCell::new(Vec::new()),
            dynamic_wall_row: RefCell::new(None),
            dynamic_wall_switch: RefCell::new(None),
            mode: RefCell::new("dark".to_owned()),
            accent: RefCell::new("#2f7fe6".to_owned()),
            tint: RefCell::new("#6d28d9".to_owned()),
            cur_wall: RefCell::new(None),
            btn_dark: RefCell::new(None),
            btn_light: RefCell::new(None),
            btn_purple: RefCell::new(None),
            btn_custom: RefCell::new(None),
            tint_row: RefCell::new(None),
            tint_btn: RefCell::new(None),
            tint_css: RefCell::new(None),
            swatch_btns: RefCell::new([const { None }; 6]),
            custom_swatch: RefCell::new(None),
            apply_panel: RefCell::new(None),
            wall_pic: RefCell::new(None),
            wall_path_lbl: RefCell::new(None),
            profiles_flow: RefCell::new(None),
            profile_entry: RefCell::new(None),
            panel_position: RefCell::new(None),
            panel_logo: RefCell::new(None),
            panel_logo_preview: RefCell::new(None),
            panel_logo_file: RefCell::new(None),
            panel_logo_file_label: RefCell::new(None),
            panel_logo_custom_row: RefCell::new(None),
            panel_scale: RefCell::new(None),
            panel_opacity: RefCell::new(None),
            panel_memory: RefCell::new(None),
            dock_enabled: RefCell::new(None),
            dock_position: RefCell::new(None),
            dock_shape: RefCell::new(None),
            dock_radius_row: RefCell::new(None),
            dock_radius: RefCell::new(None),
            dock_margin_row: RefCell::new(None),
            dock_margin: RefCell::new(None),
            dock_autohide: RefCell::new(None),
            dock_icon_size: RefCell::new(None),
            dock_opacity: RefCell::new(None),
            taskbar_when_dock_hidden: RefCell::new(None),
            launcher_scale: RefCell::new(None),
            launcher_opacity: RefCell::new(None),
            popup_mode_switch: RefCell::new(None),
            popup_scale: RefCell::new(None),
            popup_opacity: RefCell::new(None),
            popup_scales: RefCell::new([const { None }; 4]),
            popup_opacities: RefCell::new([const { None }; 4]),
            panel_status_label: RefCell::new(None),
            win_active_opacity: RefCell::new(None),
            win_inactive_opacity: RefCell::new(None),
            win_shape_sharp: RefCell::new(None),
            win_shape_rounded: RefCell::new(None),
            win_shape_custom: RefCell::new(None),
            win_radius_row: RefCell::new(None),
            win_radius_scale: RefCell::new(None),
            win_custom_row: RefCell::new(None),
            win_mask_preview: RefCell::new(None),
            win_mask_rev: Cell::new(0),
            win_status_label: RefCell::new(None),
            win_loading: Cell::new(false),
            win_timeout: Cell::new(None),
            layouts: RefCell::new(Vec::new()),
            addable_codes: RefCell::new(Vec::new()),
            kbd_list: RefCell::new(None),
            dd_add_layout: RefCell::new(None),
            btn_add_layout: RefCell::new(None),
            dd_toggle: RefCell::new(None),
            kbd_status_lbl: RefCell::new(None),
            loading: Cell::new(false),
            displays: RefCell::new(None),
            power_status_label: RefCell::new(None),
            power_profile_label: RefCell::new(None),
            power_profile_buttons: RefCell::new([const { None }; 3]),
            power_pending: Cell::new(false),
            workspace_buttons: RefCell::new([const { None }; 5]),
            workspace_status_label: RefCell::new(None),
            workspace_pending: Cell::new(false),
            default_app_labels: RefCell::new([const { None }; 6]),
            autostart_status_label: RefCell::new(None),
            autostart_list: RefCell::new(None),
            search_descriptions_switch: RefCell::new(None),
            search_commands_switch: RefCell::new(None),
            search_loading: Cell::new(false),
            wellbeing_switch: RefCell::new(None),
            wellbeing_interval: RefCell::new(None),
            wellbeing_status_label: RefCell::new(None),
            wellbeing_loading: Cell::new(false),
            mouse_speed_scale: RefCell::new(None),
            mouse_scroll_scale: RefCell::new(None),
            touchpad_speed_scale: RefCell::new(None),
            touchpad_scroll_scale: RefCell::new(None),
            natural_scroll_switch: RefCell::new(None),
            tap_to_click_switch: RefCell::new(None),
            disable_while_typing_switch: RefCell::new(None),
            mouse_status_label: RefCell::new(None),
            mouse_loading: Cell::new(false),
            color_warm_switch: RefCell::new(None),
            color_temperature_scale: RefCell::new(None),
            color_status_label: RefCell::new(None),
            color_loading: Cell::new(false),
            color_timeout: Cell::new(None),
            printers_list: RefCell::new(None),
            printers_status_label: RefCell::new(None),
            printers_enable_button: RefCell::new(None),
            printers_add_button: RefCell::new(None),
            access_large_text_switch: RefCell::new(None),
            access_reduce_motion_switch: RefCell::new(None),
            access_cursor_size_scale: RefCell::new(None),
            access_status_label: RefCell::new(None),
            access_loading: Cell::new(false),
            privacy_lock_switch: RefCell::new(None),
            privacy_lock_delay: RefCell::new(None),
            privacy_lock_sleep: RefCell::new(None),
            privacy_microphone_switch: RefCell::new(None),
            privacy_clipboard_switch: RefCell::new(None),
            privacy_status_label: RefCell::new(None),
            privacy_loading: Cell::new(false),
            about_logo: RefCell::new(None),
            system_kernel_label: RefCell::new(None),
            system_compositor_label: RefCell::new(None),
            system_components_label: RefCell::new(None),
            system_updates_label: RefCell::new(None),
            system_updates_list: RefCell::new(None),
            system_updates_button: RefCell::new(None),
            system_install_button: RefCell::new(None),
            system_cancel_button: RefCell::new(None),
            system_results: RefCell::new(None),
            system_process: RefCell::new(None),
            system_updates_running: Cell::new(false),
            system_updates_cancelled: Cell::new(false),
            system_updates_timed_out: Cell::new(false),
            system_check_timeout: Cell::new(None),
            system_installing: Cell::new(false),
            input_timeout: Cell::new(None),
            input_status: RefCell::new(None),
            input_typography: Cell::new(false),
            capturing_shortcut: Cell::new(false),
        })
    }

    fn filter_row(&self, row: &gtk::ListBoxRow) -> bool {
        let words = self.words.borrow();
        if words.is_empty() {
            return true;
        }
        let Some(haystack) = self.row_keywords.borrow().get(row).cloned() else {
            return false;
        };
        words.iter().all(|w| w.is_empty() || haystack.contains(w))
    }

    fn select_page(&self, index: usize) {
        let Some(list) = self.nav.borrow().clone() else {
            return;
        };
        if let Some(search) = self.search.borrow().as_ref() {
            search.set_text("");
        }
        let Some(row) = list.row_at_index(index as i32) else {
            return;
        };
        list.select_row(Some(&row));
        if self.compact.get() {
            if let Some(btn) = self.nav_menu.borrow().as_ref() {
                btn.popdown();
            }
        } else {
            row.grab_focus();
            schedule_reveal_selected(&list);
        }
    }

    fn update_layout(&self, width: i32, height: i32) {
        let compact = width < 900;
        if compact
            && let Some(sidebar) = self.sidebar.borrow().as_ref()
        {
            sidebar.set_size_request(264, (height - 140).clamp(152, 540));
        }
        if self.compact.get() == compact {
            return;
        }
        self.compact.set(compact);
        let (Some(win), Some(nav_menu), Some(sidebar)) = (
            self.window.borrow().clone(),
            self.nav_menu.borrow().clone(),
            self.sidebar.borrow().clone(),
        ) else {
            return;
        };
        let Some(root) = win.child().and_downcast::<gtk::Box>() else {
            return;
        };
        let popover = nav_menu.popover().and_downcast::<gtk::Popover>();
        if compact {
            root.remove(&sidebar);
            if let Some(popover) = popover {
                popover.set_child(Some(&sidebar));
            }
        } else {
            nav_menu.popdown();
            if let Some(popover) = popover {
                popover.set_child(None::<&gtk::Widget>);
            }
            sidebar.set_size_request(240, -1);
            root.prepend(&sidebar);
        }
        nav_menu.set_visible(compact);
    }

    fn on_activate(self: &Rc<Self>, app: &gtk::Application) {
        if let Some(win) = self.window.borrow().as_ref() {
            win.present();
            return;
        }
        plume::install_style(app);
        plume::stylesheet(c"settings.css");
        if let Some(display) = gdk::Display::default() {
            let swatches = gtk::CssProvider::new();
            let mut css = String::new();
            for (i, hex) in ACCENT_PRESETS.iter().enumerate() {
                css.push_str(&format!("button.ps-swatch-{i} {{ background: {hex}; }}"));
            }
            swatches.load_from_string(&css);
            gtk::style_context_add_provider_for_display(
                &display,
                &swatches,
                gtk::STYLE_PROVIDER_PRIORITY_USER + 4,
            );
        }

        let (mode, accent, tint) = load_theme_state();
        self.style.replace(model::load_theme_style());
        self.dynamic_wallpaper.set(model::load_dynamic_wallpaper());
        self.mode.replace(mode);
        self.accent.replace(accent);
        self.tint.replace(tint);

        let win = gtk::ApplicationWindow::builder()
            .application(app)
            .title("Настройки Plume")
            .default_width(960)
            .default_height(640)
            .build();
        win.add_css_class("plume-app");
        win.add_css_class("plume-settings-win");

        let header = plume::header_bar();
        win.set_titlebar(Some(&header));
        let nav_menu = gtk::MenuButton::new();
        nav_menu.set_icon_name("sidebar-show-symbolic");
        nav_menu.set_tooltip_text(Some("Разделы настроек (Ctrl+F)"));
        let menu_popover = gtk::Popover::new();
        menu_popover.add_css_class("ps-nav-menu");
        nav_menu.set_popover(Some(&menu_popover));
        nav_menu.set_visible(false);
        header.pack_start(&nav_menu);

        let root = gtk::Box::new(Orientation::Horizontal, 0);
        win.set_child(Some(&root));
        let sidebar = gtk::Box::new(Orientation::Vertical, 4);
        sidebar.add_css_class("ps-sidebar");
        sidebar.set_size_request(240, -1);
        root.append(&sidebar);

        let search = gtk::SearchEntry::new();
        search.add_css_class("ps-nav-search");
        search.set_placeholder_text(Some("Поиск настроек"));
        search.set_tooltip_text(Some("Поиск настроек (Ctrl+F)"));
        sidebar.append(&search);

        let nav = gtk::ListBox::new();
        nav.add_css_class("ps-nav");
        nav.set_selection_mode(gtk::SelectionMode::Single);
        // Arrows change sections. Tab should reach the selected page's controls.
        plume::list_box_tab_item(&nav);
        for (i, page) in PAGES.iter().enumerate() {
            let hbox = gtk::Box::new(Orientation::Horizontal, 8);
            let icon = gtk::Image::from_icon_name(page.icon);
            icon.add_css_class("ps-nav-icon");
            let label = plume::label(page.title, "");
            label.set_ellipsize(pango::EllipsizeMode::End);
            hbox.append(&icon);
            hbox.append(&label);
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&hbox));
            let kw = format!("{} {} {}", page.title, page.id, page.keywords).to_lowercase();
            self.row_pages.borrow_mut().insert(row.clone(), i);
            self.row_keywords.borrow_mut().insert(row.clone(), kw);
            nav.append(&row);
        }

        nav.set_filter_func(glib::clone!(
            #[weak(rename_to = state)]
            self,
            #[upgrade_or]
            true,
            move |row| state.filter_row(row)
        ));
        nav.set_header_func(glib::clone!(
            #[weak(rename_to = state)]
            self,
            move |row, before| {
                let show = before.is_some()
                    && state.words.borrow().is_empty()
                    && state
                        .row_pages
                        .borrow()
                        .get(row)
                        .is_some_and(|&idx| PAGES[idx].new_group);
                if show && row.header().is_none() {
                    row.set_header(Some(&gtk::Separator::new(Orientation::Horizontal)));
                } else if !show {
                    row.set_header(None::<&gtk::Widget>);
                }
            }
        ));

        let empty = plume::label("Ничего не найдено", "ps-muted");
        empty.set_margin_top(16);
        nav.set_placeholder(Some(&empty));

        let scroll = gtk::ScrolledWindow::new();
        scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&nav));
        scroll.vadjustment().connect_page_size_notify(glib::clone!(
            #[weak]
            nav,
            move |_| schedule_reveal_selected(&nav)
        ));
        sidebar.append(&scroll);

        let stack = gtk::Stack::new();
        stack.set_hhomogeneous(false);
        stack.set_vhomogeneous(false);
        stack.set_transition_type(gtk::StackTransitionType::Crossfade);
        stack.set_transition_duration(120);
        stack.set_hexpand(true);
        stack.set_vexpand(true);
        root.append(&stack);

        self.window.replace(Some(win.clone()));
        self.stack.replace(Some(stack.clone()));
        self.nav.replace(Some(nav.clone()));
        self.search.replace(Some(search.clone()));
        self.sidebar.replace(Some(sidebar));
        self.nav_menu.replace(Some(nav_menu));

        win.connect_realize(glib::clone!(
            #[weak(rename_to = state)]
            self,
            move |win| {
                if let Some(surface) = win.surface() {
                    surface.connect_layout(glib::clone!(
                        #[weak]
                        state,
                        move |_, width, height| state.update_layout(width, height)
                    ));
                }
            }
        ));

        let state_weak = Rc::downgrade(self);
        plume::watch(&win, "theme.ini", move || {
            let Some(state) = state_weak.upgrade() else {
                return;
            };
            let was_mode = state.mode.borrow().clone();
            let was_accent = state.accent.borrow().clone();
            let was_tint = state.tint.borrow().clone();
            let was_style = state.style.borrow().clone();
            let was_dyn = state.dynamic_wallpaper.get();
            let now_style = model::load_theme_style();
            let now_dyn = model::load_dynamic_wallpaper();
            let (mode, accent, tint) = load_theme_state();
            let now_mode = mode.clone();
            let now_accent = accent.clone();
            let now_tint = tint.clone();
            state.style.replace(now_style.clone());
            state.dynamic_wallpaper.set(now_dyn);
            state.mode.replace(mode);
            state.accent.replace(accent);
            state.tint.replace(tint);
            appearance::apply_window_css(&state);
            if state.wall_pic.borrow().is_some()
                && (was_style != now_style
                    || was_dyn != now_dyn
                    || was_mode != now_mode
                    || !was_accent.eq_ignore_ascii_case(&now_accent)
                    || !was_tint.eq_ignore_ascii_case(&now_tint))
            {
                appearance::update_wall_preview(&state);
            }
        });

        nav.connect_row_selected(glib::clone!(
            #[weak(rename_to = state)]
            self,
            move |_, row| {
                let Some(row) = row else { return };
                let Some(&idx) = state.row_pages.borrow().get(row) else {
                    return;
                };
                let page = &PAGES[idx];
                let Some(stack) = state.stack.borrow().clone() else {
                    return;
                };
                if stack.child_by_name(page.id).is_none() {
                    let content = (page.build)(&state);
                    if let Some(scroll) = content.downcast_ref::<gtk::ScrolledWindow>()
                        && let Some(viewport) = scroll.child().and_downcast::<gtk::Viewport>()
                        && let Some(body) = viewport.child()
                    {
                        let body_weak = body.downgrade();
                        scroll.hadjustment().connect_page_size_notify(move |adj| {
                            if let Some(body) = body_weak.upgrade() {
                                let available = adj.page_size() as i32;
                                let margin = ((available - 844) / 2).max(0);
                                body.set_margin_start(margin);
                                body.set_margin_end(margin);
                                if available < 610 {
                                    body.add_css_class("narrow");
                                } else {
                                    body.remove_css_class("narrow");
                                }
                            }
                        });
                    }
                    stack.add_named(&content, Some(page.id));
                }
                stack.set_visible_child_name(page.id);
                if let Some(refresh) = page.refresh {
                    refresh(&state);
                }
            }
        ));
        nav.connect_row_activated(glib::clone!(
            #[weak(rename_to = state)]
            self,
            move |_, _| {
                if state.compact.get()
                    && let Some(btn) = state.nav_menu.borrow().as_ref()
                {
                    btn.popdown();
                }
            }
        ));

        search.connect_changed(glib::clone!(
            #[weak(rename_to = state)]
            self,
            move |entry| {
                let needle = entry.text().to_lowercase();
                let trimmed = needle.trim();
                let words = if trimmed.is_empty() {
                    Vec::new()
                } else {
                    trimmed
                        .split([' ', '\t'])
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect()
                };
                state.words.replace(words);
                if let Some(nav) = state.nav.borrow().as_ref() {
                    nav.invalidate_filter();
                    nav.invalidate_headers();
                }
            }
        ));
        search.connect_activate(glib::clone!(
            #[weak(rename_to = state)]
            self,
            move |_| {
                let Some(nav) = state.nav.borrow().clone() else {
                    return;
                };
                for i in 0..PAGES.len() {
                    if let Some(row) = nav.row_at_index(i as i32)
                        && state.filter_row(&row)
                    {
                        state.select_page(i);
                        return;
                    }
                }
            }
        ));

        win.connect_is_active_notify(glib::clone!(
            #[weak(rename_to = state)]
            self,
            move |win| {
                if !win.is_active() {
                    return;
                }
                let visible = state
                    .stack
                    .borrow()
                    .as_ref()
                    .and_then(gtk::Stack::visible_child_name);
                if visible.as_deref() == Some("multitasking") {
                    desktop::refresh_workspaces(&state);
                }
            }
        ));
        win.connect_close_request(glib::clone!(
            #[weak(rename_to = state)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_| {
                if let Some(id) = state.input_timeout.take() {
                    id.remove();
                    let flag = if state.input_typography.replace(false) {
                        c"--typography"
                    } else {
                        c"--input"
                    };
                    plume::start(c"plume-apply-theme", Some(flag));
                }
                if let Some(id) = state.color_timeout.take() {
                    id.remove();
                    devices::save_and_apply_color(&state);
                }
                if let Some(id) = state.win_timeout.take() {
                    id.remove();
                    appearance::flush_windows_settings(&state);
                }
                if let Some(id) = state.system_check_timeout.take() {
                    id.remove();
                }
                system::stop_system_check(&state);
                state.system_process.replace(None);
                glib::Propagation::Proceed
            }
        ));

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = state)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, mods| {
                if state.capturing_shortcut.get() {
                    return glib::Propagation::Proceed;
                }
                let lower = key.to_lower();
                if mods.contains(gdk::ModifierType::CONTROL_MASK)
                    && (lower == gdk::Key::f || lower == gdk::Key::Cyrillic_a)
                {
                    if state.compact.get()
                        && let Some(btn) = state.nav_menu.borrow().as_ref()
                    {
                        btn.popup();
                    }
                    if let Some(entry) = state.search.borrow().as_ref() {
                        entry.grab_focus();
                        entry.select_region(0, -1);
                    }
                    return glib::Propagation::Stop;
                }
                if key == gdk::Key::Escape && !state.words.borrow().is_empty() {
                    if let Some(entry) = state.search.borrow().as_ref() {
                        entry.set_text("");
                    }
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        win.add_controller(keys);

        self.select_page(self.initial_page.get());
        win.present();
    }
}

fn schedule_reveal_selected(nav: &gtk::ListBox) {
    let tries = std::cell::Cell::new(0u8);
    nav.add_tick_callback(move |nav, _| {
        let attempt = tries.get().saturating_add(1);
        tries.set(attempt);
        if attempt > 10 {
            return glib::ControlFlow::Break;
        }
        let Some(row) = nav.selected_row() else {
            return glib::ControlFlow::Break;
        };
        if !row.is_child_visible() {
            return glib::ControlFlow::Break;
        }
        let Some(scroll) = nav
            .ancestor(gtk::ScrolledWindow::static_type())
            .and_downcast::<gtk::ScrolledWindow>()
        else {
            return glib::ControlFlow::Break;
        };
        let pos = scroll.vadjustment();
        let Some(rect) = row.compute_bounds(nav) else {
            return glib::ControlFlow::Continue;
        };
        if pos.page_size() <= 0.0 || rect.height() <= 0.0 {
            return glib::ControlFlow::Continue;
        }
        let first = pos.value();
        let last = first + pos.page_size();
        let top = rect.y() as f64;
        let height = rect.height() as f64;
        if top < first || top + height > last {
            pos.set_value(top - (pos.page_size() - height) / 2.0);
        }
        glib::ControlFlow::Break
    });
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id("org.ouvert.plume.settings")
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.add_main_option(
        "page",
        glib::Char::from(b'p'),
        glib::OptionFlags::NONE,
        glib::OptionArg::String,
        "Открыть раздел настроек",
        Some("РАЗДЕЛ"),
    );

    let state = SettingsApp::new();
    app.connect_command_line(glib::clone!(
        #[strong]
        state,
        move |app, cmd| {
            let options = cmd.options_dict();
            if let Ok(Some(page)) = options.lookup::<String>("page") {
                let Some(idx) = PAGES.iter().position(|p| p.id == page) else {
                    if let Ok(msg) = CString::new(format!("Нет раздела «{page}»\n")) {
                        plume::cmdline_printerr(cmd, &msg);
                    }
                    return glib::ExitCode::from(2);
                };
                state.initial_page.set(idx);
                if state.window.borrow().is_some() {
                    state.select_page(idx);
                }
            }
            app.activate();
            glib::ExitCode::SUCCESS
        }
    ));
    app.connect_activate(glib::clone!(
        #[strong]
        state,
        move |app| state.on_activate(app)
    ));
    app.run()
}
