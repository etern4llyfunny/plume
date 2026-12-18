#include "plume-terminal-settings.h"
#include <errno.h>

#define GROUP "Terminal"

enum { SYSTEM, DARK, LIGHT, OCEAN, PAPER, CUSTOM };
static const char *const schemes[] = { "system", "dark", "light", "ocean", "paper", "custom", NULL };
static const char *const shapes[] = { "block", "ibeam", "underline", NULL };

static char *settings_path(void) {
    return g_build_filename(g_get_user_config_dir(), "plume", "terminal.ini", NULL);
}

static int number(GKeyFile *file, const char *key, int fallback, int min, int max) {
    g_autoptr(GError) error = NULL;
    int value = g_key_file_get_integer(file, GROUP, key, &error);
    return error || value < min || value > max ? fallback : value;
}

static gboolean flag(GKeyFile *file, const char *key, gboolean fallback) {
    g_autoptr(GError) error = NULL;
    gboolean value = g_key_file_get_boolean(file, GROUP, key, &error);
    return error ? fallback : value;
}

static guint choice(GKeyFile *file, const char *key, const char *const names[]) {
    g_autofree char *value = g_key_file_get_string(file, GROUP, key, NULL);
    for (guint i = 0; names[i]; i++)
        if (g_strcmp0(names[i], value) == 0) return i;
    return 0;
}

static void set_scheme(TerminalPrefs *prefs) {
    static const char *const colors[][3] = {
        [DARK]  = { "#e3e8ef", "#16181c", "#82baff" },
        [LIGHT] = { "#202631", "#f6f7f9", "#195eb3" },
        [OCEAN] = { "#d9eff7", "#0c2533", "#69e4d2" },
        [PAPER] = { "#423729", "#fbf2dd", "#a4471d" }
    };
    if (prefs->scheme == CUSTOM) return;
    guint i = prefs->scheme == SYSTEM ? (plume_theme().light ? LIGHT : DARK) : prefs->scheme;
    gdk_rgba_parse(&prefs->foreground, colors[i][0]);
    gdk_rgba_parse(&prefs->background, colors[i][1]);
    gdk_rgba_parse(&prefs->cursor, colors[i][2]);
}

static void load_color(GKeyFile *file, const char *key, GdkRGBA *color) {
    g_autofree char *text = g_key_file_get_string(file, GROUP, key, NULL);
    if (plume_valid_color(text)) gdk_rgba_parse(color, text);
}

static TerminalPrefs *read_prefs(GKeyFile *file) {
    TerminalPrefs *prefs = g_new0(TerminalPrefs, 1);
    prefs->family = g_key_file_get_string(file, GROUP, "font", NULL);
    if (!prefs->family || !*prefs->family) {
        g_free(prefs->family);
        prefs->family = g_strdup("Monospace");
    }
    prefs->size = number(file, "size", 12, 6, 48);
    prefs->padding = number(file, "padding", 12, 0, 48);
    prefs->opacity = number(file, "opacity", 100, 50, 100);
    prefs->scrollback = number(file, "scrollback", 10000, 0, 1000000);
    prefs->shape = choice(file, "cursor_shape", shapes);
    prefs->blink = flag(file, "cursor_blink", TRUE);
    prefs->bell = flag(file, "bell", FALSE);
    prefs->scrollbar = flag(file, "scrollbar", TRUE);
    prefs->scroll_output = flag(file, "scroll_on_output", FALSE);
    prefs->inherit_directory = flag(file, "inherit_directory", TRUE);
    prefs->confirm_close = flag(file, "confirm_close", TRUE);
    prefs->confirm_paste = flag(file, "confirm_paste", TRUE);
    prefs->shell = g_key_file_get_string(file, GROUP, "shell", NULL);
    prefs->directory = g_key_file_get_string(file, GROUP, "directory", NULL);
    prefs->scheme = choice(file, "theme", schemes);
    if (prefs->scheme == CUSTOM) {
        prefs->scheme = DARK;
        set_scheme(prefs);
        prefs->scheme = CUSTOM;
        load_color(file, "foreground", &prefs->foreground);
        load_color(file, "background", &prefs->background);
        load_color(file, "cursor", &prefs->cursor);
    } else set_scheme(prefs);
    return prefs;
}

TerminalPrefs *terminal_prefs_load(void) {
    g_autofree char *path = settings_path();
    g_autoptr(GKeyFile) file = g_key_file_new();
    g_key_file_load_from_file(file, path, G_KEY_FILE_NONE, NULL);
    return read_prefs(file);
}

void terminal_prefs_free(TerminalPrefs *prefs) {
    g_free(prefs->family);
    g_free(prefs->shell);
    g_free(prefs->directory);
    g_free(prefs);
}

static void write_color(GKeyFile *file, const char *key, const GdkRGBA *color) {
    char value[8];
    g_snprintf(value, sizeof(value), "#%02x%02x%02x", (guint)(color->red * 255 + 0.5),
        (guint)(color->green * 255 + 0.5), (guint)(color->blue * 255 + 0.5));
    g_key_file_set_string(file, GROUP, key, value);
}

static gboolean save_prefs(const TerminalPrefs *prefs, GError **error) {
    g_autofree char *path = settings_path();
    g_autofree char *dir = g_path_get_dirname(path);
    if (g_mkdir_with_parents(dir, 0700) < 0) {
        g_set_error_literal(error, G_FILE_ERROR, g_file_error_from_errno(errno), g_strerror(errno));
        return FALSE;
    }
    g_autoptr(GKeyFile) file = g_key_file_new();
    g_autoptr(GError) load_error = NULL;
    if (!g_key_file_load_from_file(file, path, G_KEY_FILE_KEEP_COMMENTS, &load_error) &&
        !g_error_matches(load_error, G_FILE_ERROR, G_FILE_ERROR_NOENT)) {
        g_propagate_error(error, g_steal_pointer(&load_error));
        return FALSE;
    }
    g_key_file_set_string(file, GROUP, "font", prefs->family);
    g_key_file_set_integer(file, GROUP, "size", prefs->size);
    g_key_file_set_integer(file, GROUP, "padding", prefs->padding);
    g_key_file_set_integer(file, GROUP, "opacity", prefs->opacity);
    g_key_file_set_integer(file, GROUP, "scrollback", prefs->scrollback);
    g_key_file_set_string(file, GROUP, "theme", schemes[prefs->scheme]);
    g_key_file_set_string(file, GROUP, "cursor_shape", shapes[prefs->shape]);
    g_key_file_set_boolean(file, GROUP, "cursor_blink", prefs->blink);
    g_key_file_set_boolean(file, GROUP, "bell", prefs->bell);
    g_key_file_set_boolean(file, GROUP, "scrollbar", prefs->scrollbar);
    g_key_file_set_boolean(file, GROUP, "scroll_on_output", prefs->scroll_output);
    g_key_file_set_boolean(file, GROUP, "inherit_directory", prefs->inherit_directory);
    g_key_file_set_boolean(file, GROUP, "confirm_close", prefs->confirm_close);
    g_key_file_set_boolean(file, GROUP, "confirm_paste", prefs->confirm_paste);
    g_key_file_set_string(file, GROUP, "shell", prefs->shell);
    g_key_file_set_string(file, GROUP, "directory", prefs->directory);
    if (prefs->scheme == CUSTOM) {
        write_color(file, "foreground", &prefs->foreground);
        write_color(file, "background", &prefs->background);
        write_color(file, "cursor", &prefs->cursor);
    }
    gsize size;
    g_autofree char *text = g_key_file_to_data(file, &size, NULL);
    return g_file_set_contents_full(path, text, size, G_FILE_SET_CONTENTS_CONSISTENT, 0600, error);
}

void terminal_prefs_apply(const TerminalPrefs *prefs, VteTerminal *terminal) {
    static const char *const ansi[][16] = {
        { "#242932", "#ff818e", "#76d798", "#efc276", "#77b2ff", "#c9a3ff", "#65d8db", "#d9dfe7",
          "#8792a1", "#ff9ba4", "#a2ecaf", "#ffda91", "#a5caff", "#dec0ff", "#96eeee", "#ffffff" },
        { "#232934", "#b52537", "#117543", "#875709", "#175fb8", "#8239b2", "#0d697c", "#c5cbd3",
          "#586270", "#c83248", "#15794b", "#965a06", "#2669cc", "#9144be", "#0b7280", "#f7f8fa" }
    };
    GdkRGBA bg = prefs->background, palette[16];
    gboolean light = bg.red * .2126 + bg.green * .7152 + bg.blue * .0722 > .55;
    bg.alpha = prefs->opacity / 100.0;
    for (guint i = 0; i < G_N_ELEMENTS(palette); i++)
        gdk_rgba_parse(&palette[i], ansi[light][i]);
    vte_terminal_set_colors(terminal, &prefs->foreground, &bg, palette, G_N_ELEMENTS(palette));
    vte_terminal_set_color_cursor(terminal, &prefs->cursor);
    vte_terminal_set_color_cursor_foreground(terminal, &prefs->background);
    vte_terminal_set_cursor_shape(terminal, (VteCursorShape)prefs->shape);
    vte_terminal_set_cursor_blink_mode(terminal, prefs->blink ? VTE_CURSOR_BLINK_ON : VTE_CURSOR_BLINK_OFF);
    g_autoptr(PangoFontDescription) font = pango_font_description_new();
    pango_font_description_set_family(font, prefs->family);
    pango_font_description_set_size(font, prefs->size * PANGO_SCALE);
    vte_terminal_set_font(terminal, font);
    vte_terminal_set_scrollback_lines(terminal, prefs->scrollback);
    vte_terminal_set_scroll_on_output(terminal, prefs->scroll_output);
    vte_terminal_set_scroll_on_keystroke(terminal, TRUE);
    vte_terminal_set_audible_bell(terminal, prefs->bell);
}

typedef struct {
    GtkWidget *window, *pages, *preview, *error;
    GtkWidget *scheme, *foreground, *background, *cursor, *family, *size, *padding, *opacity;
    GtkWidget *shape, *blink, *bell, *scrollbar, *scrollback, *scroll_output;
    GtkWidget *shell, *directory, *inherit_directory, *confirm_close, *confirm_paste;
    GdkRGBA custom_fg, custom_bg, custom_cursor;
    gboolean loading;
} Form;

static GtkWidget *add_page(Form *form, const char *name, const char *title) {
    GtkWidget *page = gtk_box_new(GTK_ORIENTATION_VERTICAL, 10);
    gtk_widget_add_css_class(page, "terminal-options");
    gtk_stack_add_titled(GTK_STACK(form->pages), page, name, title);
    return page;
}

static GtkWidget *add_row(GtkWidget *box, const char *name, GtkWidget *control) {
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    GtkWidget *label = plume_label(name, NULL);
    gtk_widget_set_hexpand(label, TRUE);
    gtk_label_set_wrap(GTK_LABEL(label), TRUE);
    gtk_label_set_mnemonic_widget(GTK_LABEL(label), control);
    gtk_widget_set_valign(control, GTK_ALIGN_CENTER);
    gtk_box_append(GTK_BOX(row), label);
    gtk_box_append(GTK_BOX(row), control);
    gtk_box_append(GTK_BOX(box), row);
    return control;
}

static GtkWidget *path_entry(GtkWidget *box, const char *title, const char *hint) {
    GtkWidget *label = plume_label(title, "plume-title");
    GtkWidget *entry = gtk_entry_new();
    gtk_label_set_mnemonic_widget(GTK_LABEL(label), entry);
    gtk_entry_set_placeholder_text(GTK_ENTRY(entry), hint);
    gtk_box_append(GTK_BOX(box), label);
    gtk_box_append(GTK_BOX(box), entry);
    return entry;
}

static GtkWidget *color_button(GtkWidget *box, const char *name) {
    GtkColorDialog *dialog = gtk_color_dialog_new();
    gtk_color_dialog_set_title(dialog, name);
    gtk_color_dialog_set_with_alpha(dialog, FALSE);
    GtkWidget *button = gtk_color_dialog_button_new(dialog);
    gtk_widget_set_tooltip_text(button, name);
    gtk_accessible_update_property(GTK_ACCESSIBLE(button), GTK_ACCESSIBLE_PROPERTY_LABEL, name, -1);
    gtk_box_append(GTK_BOX(box), button);
    return button;
}

static GtkWidget *font_list(void) {
    PangoFontFamily **families;
    int count;
    pango_font_map_list_families(pango_cairo_font_map_get_default(), &families, &count);
    GtkStringList *names = gtk_string_list_new((const char *[]) { "Monospace", NULL });
    for (int i = 0; i < count; i++) {
        const char *name = pango_font_family_get_name(families[i]);
        if (pango_font_family_is_monospace(families[i]) && g_ascii_strcasecmp(name, "Monospace"))
            gtk_string_list_append(names, name);
    }
    g_free(families);
    GtkWidget *list = gtk_drop_down_new(G_LIST_MODEL(names), NULL);
    gtk_drop_down_set_enable_search(GTK_DROP_DOWN(list), TRUE);
    return list;
}

static void set_colors(Form *form, const TerminalPrefs *prefs) {
    gtk_color_dialog_button_set_rgba(GTK_COLOR_DIALOG_BUTTON(form->foreground), &prefs->foreground);
    gtk_color_dialog_button_set_rgba(GTK_COLOR_DIALOG_BUTTON(form->background), &prefs->background);
    gtk_color_dialog_button_set_rgba(GTK_COLOR_DIALOG_BUTTON(form->cursor), &prefs->cursor);
}

static TerminalPrefs *form_values(Form *form) {
    TerminalPrefs *prefs = g_new0(TerminalPrefs, 1);
    GtkStringObject *family = gtk_drop_down_get_selected_item(GTK_DROP_DOWN(form->family));
    prefs->family = g_strdup(family ? gtk_string_object_get_string(family) : "Monospace");
    prefs->scheme = gtk_drop_down_get_selected(GTK_DROP_DOWN(form->scheme));
    prefs->foreground = *gtk_color_dialog_button_get_rgba(GTK_COLOR_DIALOG_BUTTON(form->foreground));
    prefs->background = *gtk_color_dialog_button_get_rgba(GTK_COLOR_DIALOG_BUTTON(form->background));
    prefs->cursor = *gtk_color_dialog_button_get_rgba(GTK_COLOR_DIALOG_BUTTON(form->cursor));
    prefs->size = gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(form->size));
    prefs->padding = gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(form->padding));
    prefs->opacity = gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(form->opacity));
    prefs->scrollback = gtk_spin_button_get_value_as_int(GTK_SPIN_BUTTON(form->scrollback));
    prefs->shape = gtk_drop_down_get_selected(GTK_DROP_DOWN(form->shape));
    prefs->blink = gtk_switch_get_active(GTK_SWITCH(form->blink));
    prefs->bell = gtk_switch_get_active(GTK_SWITCH(form->bell));
    prefs->scrollbar = gtk_switch_get_active(GTK_SWITCH(form->scrollbar));
    prefs->scroll_output = gtk_switch_get_active(GTK_SWITCH(form->scroll_output));
    prefs->inherit_directory = gtk_switch_get_active(GTK_SWITCH(form->inherit_directory));
    prefs->confirm_close = gtk_switch_get_active(GTK_SWITCH(form->confirm_close));
    prefs->confirm_paste = gtk_switch_get_active(GTK_SWITCH(form->confirm_paste));
    prefs->shell = g_strdup(gtk_editable_get_text(GTK_EDITABLE(form->shell)));
    prefs->directory = g_strdup(gtk_editable_get_text(GTK_EDITABLE(form->directory)));
    g_strstrip(prefs->shell);
    g_strstrip(prefs->directory);
    return prefs;
}

static void refresh_preview(GObject *source, GParamSpec *spec, gpointer data) {
    (void)spec;
    Form *form = data;
    if (form->loading) return;
    form->loading = TRUE;
    if (GTK_IS_COLOR_DIALOG_BUTTON(source))
        gtk_drop_down_set_selected(GTK_DROP_DOWN(form->scheme), CUSTOM);
    g_autoptr(TerminalPrefs) prefs = form_values(form);
    if (GTK_IS_COLOR_DIALOG_BUTTON(source)) {
        form->custom_fg = prefs->foreground;
        form->custom_bg = prefs->background;
        form->custom_cursor = prefs->cursor;
    } else if (prefs->scheme == CUSTOM) {
        prefs->foreground = form->custom_fg;
        prefs->background = form->custom_bg;
        prefs->cursor = form->custom_cursor;
    }
    set_scheme(prefs);
    set_colors(form, prefs);
    terminal_prefs_apply(prefs, VTE_TERMINAL(form->preview));
    form->loading = FALSE;
}

static void fill_form(Form *form, const TerminalPrefs *prefs) {
    form->loading = TRUE;
    form->custom_fg = prefs->foreground;
    form->custom_bg = prefs->background;
    form->custom_cursor = prefs->cursor;
    GtkDropDown *family = GTK_DROP_DOWN(form->family);
    GtkStringList *names = GTK_STRING_LIST(gtk_drop_down_get_model(family));
    guint selected = 0;
    for (guint i = 0; i < g_list_model_get_n_items(G_LIST_MODEL(names)); i++)
        if (!g_ascii_strcasecmp(prefs->family, gtk_string_list_get_string(names, i))) selected = i;
    gtk_drop_down_set_selected(family, selected);
    gtk_drop_down_set_selected(GTK_DROP_DOWN(form->scheme), prefs->scheme);
    set_colors(form, prefs);
    gtk_spin_button_set_value(GTK_SPIN_BUTTON(form->size), prefs->size);
    gtk_spin_button_set_value(GTK_SPIN_BUTTON(form->padding), prefs->padding);
    gtk_spin_button_set_value(GTK_SPIN_BUTTON(form->opacity), prefs->opacity);
    gtk_spin_button_set_value(GTK_SPIN_BUTTON(form->scrollback), prefs->scrollback);
    gtk_drop_down_set_selected(GTK_DROP_DOWN(form->shape), prefs->shape);
    gtk_switch_set_active(GTK_SWITCH(form->blink), prefs->blink);
    gtk_switch_set_active(GTK_SWITCH(form->bell), prefs->bell);
    gtk_switch_set_active(GTK_SWITCH(form->scrollbar), prefs->scrollbar);
    gtk_switch_set_active(GTK_SWITCH(form->scroll_output), prefs->scroll_output);
    gtk_switch_set_active(GTK_SWITCH(form->inherit_directory), prefs->inherit_directory);
    gtk_switch_set_active(GTK_SWITCH(form->confirm_close), prefs->confirm_close);
    gtk_switch_set_active(GTK_SWITCH(form->confirm_paste), prefs->confirm_paste);
    gtk_editable_set_text(GTK_EDITABLE(form->shell), prefs->shell ? prefs->shell : "");
    gtk_editable_set_text(GTK_EDITABLE(form->directory), prefs->directory ? prefs->directory : "");
    gtk_widget_set_visible(form->error, FALSE);
    terminal_prefs_apply(prefs, VTE_TERMINAL(form->preview));
    form->loading = FALSE;
}

static void reset_form(GtkButton *button, gpointer data) {
    (void)button;
    g_autoptr(GKeyFile) empty = g_key_file_new();
    g_autoptr(TerminalPrefs) defaults = read_prefs(empty);
    fill_form(data, defaults);
}

static void save_form(GtkButton *button, gpointer data) {
    (void)button;
    Form *form = data;
    g_autoptr(TerminalPrefs) prefs = form_values(form);
    g_autoptr(GError) error = NULL;
    const char *message;
    if (*prefs->shell && (!g_path_is_absolute(prefs->shell) ||
        !g_file_test(prefs->shell, G_FILE_TEST_IS_REGULAR) ||
        !g_file_test(prefs->shell, G_FILE_TEST_IS_EXECUTABLE))) {
        message = "Укажи полный путь к исполняемому файлу оболочки.";
        gtk_stack_set_visible_child_name(GTK_STACK(form->pages), "startup");
        gtk_widget_grab_focus(form->shell);
    } else if (*prefs->directory && (!g_path_is_absolute(prefs->directory) ||
            !g_file_test(prefs->directory, G_FILE_TEST_IS_DIR))) {
        message = "Укажи полный путь к существующей папке.";
        gtk_stack_set_visible_child_name(GTK_STACK(form->pages), "startup");
        gtk_widget_grab_focus(form->directory);
    } else if (gdk_rgba_equal(&prefs->background, &prefs->foreground)) {
        message = "Выбери разные цвета для текста и фона.";
        gtk_stack_set_visible_child_name(GTK_STACK(form->pages), "appearance");
    } else if (!save_prefs(prefs, &error)) {
        message = error->message;
    } else {
        gtk_window_destroy(GTK_WINDOW(form->window));
        return;
    }
    gtk_label_set_text(GTK_LABEL(form->error), message);
    gtk_widget_set_visible(form->error, TRUE);
}

static void build_options(Form *form) {
    GtkWidget *page = add_page(form, "appearance", "Оформление");
    const char *themes[] = { "Как в Plume", "Тёмная", "Светлая", "Океан", "Бумага", "Своя", NULL };
    form->scheme = add_row(page, "Цветовая схема", gtk_drop_down_new_from_strings(themes));
    GtkWidget *colors = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    form->foreground = color_button(colors, "Цвет текста");
    form->background = color_button(colors, "Цвет фона");
    form->cursor = color_button(colors, "Цвет курсора");
    add_row(page, "Текст, фон и курсор", colors);
    form->family = add_row(page, "Шрифт", font_list());
    form->size = add_row(page, "Размер шрифта, пт", gtk_spin_button_new_with_range(6, 48, 1));
    form->padding = add_row(page, "Отступы, пикс.", gtk_spin_button_new_with_range(0, 48, 1));
    form->opacity = add_row(page, "Непрозрачность фона, %", gtk_spin_button_new_with_range(50, 100, 1));

    page = add_page(form, "behavior", "Поведение");
    const char *cursors[] = { "Блок", "Вертикальная черта", "Подчёркивание", NULL };
    form->shape = add_row(page, "Форма курсора", gtk_drop_down_new_from_strings(cursors));
    form->blink = add_row(page, "Мигание курсора", gtk_switch_new());
    form->scrollback = add_row(page, "Строк в истории", gtk_spin_button_new_with_range(0, 1000000, 100));
    form->scrollbar = add_row(page, "Полоса прокрутки", gtk_switch_new());
    form->scroll_output = add_row(page, "Прокручивать при выводе текста", gtk_switch_new());
    form->bell = add_row(page, "Звуковой сигнал", gtk_switch_new());
    form->confirm_close = add_row(page, "Подтверждать закрытие активных задач", gtk_switch_new());
    form->confirm_paste = add_row(page, "Подтверждать вставку нескольких строк", gtk_switch_new());

    page = add_page(form, "startup", "Запуск");
    form->shell = path_entry(page, "Оболочка", "Системная оболочка");
    form->directory = path_entry(page, "Начальная папка", g_get_home_dir());
    form->inherit_directory = add_row(page, "Открывать вкладки в текущей папке", gtk_switch_new());
    GtkWidget *hint = plume_label("Укажи полный путь, например /bin/bash. Оставь поля пустыми, "
        "чтобы использовать системную оболочку и домашнюю папку. Изменения действуют для новых сеансов.",
        "plume-muted");
    gtk_label_set_wrap(GTK_LABEL(hint), TRUE);
    gtk_box_append(GTK_BOX(page), hint);

    g_signal_connect(form->scheme, "notify::selected", G_CALLBACK(refresh_preview), form);
    g_signal_connect(form->family, "notify::selected", G_CALLBACK(refresh_preview), form);
    g_signal_connect(form->size, "notify::value", G_CALLBACK(refresh_preview), form);
    g_signal_connect(form->opacity, "notify::value", G_CALLBACK(refresh_preview), form);
    g_signal_connect(form->foreground, "notify::rgba", G_CALLBACK(refresh_preview), form);
    g_signal_connect(form->background, "notify::rgba", G_CALLBACK(refresh_preview), form);
    g_signal_connect(form->cursor, "notify::rgba", G_CALLBACK(refresh_preview), form);
    g_signal_connect(form->shape, "notify::selected", G_CALLBACK(refresh_preview), form);
    g_signal_connect(form->blink, "notify::active", G_CALLBACK(refresh_preview), form);
}

static gboolean form_key(GtkEventControllerKey *keys, guint key, guint code,
    GdkModifierType mods, gpointer data) {
    (void)keys; (void)code; (void)mods;
    if (key != GDK_KEY_Escape) return FALSE;
    gtk_window_close(GTK_WINDOW(data));
    return TRUE;
}

void terminal_prefs_show(GtkApplication *app, GtkWidget *parent) {
    Form *form = g_new0(Form, 1);
    const char *title = "Настройки терминала";
    if (parent) form->window = plume_dialog_window(parent, title, 520, 576);
    else {
        form->window = plume_app_window(app);
        gtk_window_set_title(GTK_WINDOW(form->window), title);
        gtk_window_set_default_size(GTK_WINDOW(form->window), 520, 576);
        gtk_window_set_titlebar(GTK_WINDOW(form->window), plume_header_bar());
    }
    g_object_set_data_full(G_OBJECT(form->window), "terminal-form", form, g_free);
    GtkEventController *keys = gtk_event_controller_key_new();
    g_signal_connect(keys, "key-pressed", G_CALLBACK(form_key), form->window);
    gtk_widget_add_controller(form->window, keys);
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(box, "terminal-form");
    gtk_window_set_child(GTK_WINDOW(form->window), box);

    form->preview = vte_terminal_new();
    vte_terminal_set_size(VTE_TERMINAL(form->preview), 24, 3);
    vte_terminal_set_input_enabled(VTE_TERMINAL(form->preview), FALSE);
    gtk_widget_set_focusable(form->preview, FALSE);
    gtk_widget_add_css_class(form->preview, "terminal-preview");
    gtk_box_append(GTK_BOX(box), form->preview);
    vte_terminal_feed(VTE_TERMINAL(form->preview),
        "\033[32mplume\033[0m \033[34m~/Проекты\033[0m $ echo Привет\r\nПривет\r\n"
        "\033[32mplume\033[0m \033[34m~/Проекты\033[0m $ ", -1);

    form->pages = gtk_stack_new();
    gtk_widget_add_css_class(form->pages, "ps-page");
    GtkWidget *switcher = gtk_stack_switcher_new();
    gtk_stack_switcher_set_stack(GTK_STACK_SWITCHER(switcher), GTK_STACK(form->pages));
    gtk_widget_set_halign(switcher, GTK_ALIGN_CENTER);
    gtk_box_append(GTK_BOX(box), switcher);
    GtkWidget *scroll = gtk_scrolled_window_new();
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    gtk_widget_set_vexpand(scroll, TRUE);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), form->pages);
    gtk_box_append(GTK_BOX(box), scroll);
    build_options(form);

    form->error = plume_label(NULL, "error");
    gtk_label_set_wrap(GTK_LABEL(form->error), TRUE);
    gtk_box_append(GTK_BOX(box), form->error);
    GtkWidget *actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *reset = gtk_button_new_with_label("По умолчанию");
    gtk_widget_add_css_class(reset, "plume-action");
    gtk_widget_set_halign(reset, GTK_ALIGN_START);
    gtk_widget_set_hexpand(reset, TRUE);
    GtkWidget *cancel = gtk_button_new_with_label("Отмена");
    gtk_widget_add_css_class(cancel, "ps-btn");
    GtkWidget *save = gtk_button_new_with_label("Сохранить");
    gtk_widget_add_css_class(save, "ps-btn-primary");
    gtk_box_append(GTK_BOX(actions), reset);
    gtk_box_append(GTK_BOX(actions), cancel);
    gtk_box_append(GTK_BOX(actions), save);
    gtk_box_append(GTK_BOX(box), actions);
    g_signal_connect(reset, "clicked", G_CALLBACK(reset_form), form);
    g_signal_connect_swapped(cancel, "clicked", G_CALLBACK(gtk_window_destroy), form->window);
    g_signal_connect(save, "clicked", G_CALLBACK(save_form), form);
    g_autofree char *path = settings_path();
    g_autoptr(GKeyFile) file = g_key_file_new();
    g_key_file_load_from_file(file, path, G_KEY_FILE_NONE, NULL);
    g_autoptr(TerminalPrefs) prefs = read_prefs(file);
    fill_form(form, prefs);
    /* Keep a saved custom palette when previewing the built-in themes. */
    load_color(file, "foreground", &form->custom_fg);
    load_color(file, "background", &form->custom_bg);
    load_color(file, "cursor", &form->custom_cursor);
    gtk_window_present(GTK_WINDOW(form->window));
}
