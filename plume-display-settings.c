#include "plume-display-settings.h"
#include "plume-ui.h"

typedef struct {
    GtkWidget *page, *box, *list, *status, *save, *layout;
    GSubprocess *trial;
    GCancellable *confirm;
    gboolean loading, dirty;
} Displays;

typedef struct {
    int width, height, mhz;
} Mode;

typedef struct {
    Displays *displays;
    char *output;
    Mode current;
    GArray *modes;
    GArray *resolutions;
    GArray *rates;
    GtkWidget *size, *rate, *apply;
} Selection;

static void free_selection(gpointer data) {
    Selection *selection = data;
    g_free(selection->output);
    g_array_unref(selection->modes);
    g_array_unref(selection->resolutions);
    g_array_unref(selection->rates);
    g_free(selection);
}

static void free_displays(gpointer data) {
    Displays *displays = data;
    g_clear_object(&displays->trial);
    g_clear_object(&displays->confirm);
    g_free(displays);
}

static void status(Displays *displays, const char *text) {
    gtk_label_set_text(GTK_LABEL(displays->status), text);
    gtk_widget_set_visible(displays->status, text && *text);
}

static void trial_finished(GObject *object, GAsyncResult *result, gpointer data) {
    g_autoptr(GtkWidget) page = data;
    Displays *displays = g_object_get_data(G_OBJECT(page), "displays");
    gboolean ok = g_subprocess_wait_check_finish(G_SUBPROCESS(object), result, NULL);
    if (displays->confirm) g_cancellable_cancel(displays->confirm);
    g_clear_object(&displays->confirm);
    g_clear_object(&displays->trial);
    if (!gtk_widget_get_root(page)) return;
    gtk_widget_set_sensitive(displays->box, TRUE);
    status(displays, ok ? "" : "Не удалось изменить режим дисплея. Проверь подключение.");
    plume_display_refresh(page);
}

static void trial_answer(GObject *object, GAsyncResult *result, gpointer data) {
    g_autoptr(GtkWidget) page = data;
    Displays *displays = g_object_get_data(G_OBJECT(page), "displays");
    int answer = gtk_alert_dialog_choose_finish(GTK_ALERT_DIALOG(object), result, NULL);
    if (!displays->trial || !displays->confirm ||
        g_cancellable_is_cancelled(displays->confirm)) return;
    GOutputStream *pipe = g_subprocess_get_stdin_pipe(displays->trial);
    if (answer == 1) g_output_stream_write_all(pipe, "1", 1, NULL, NULL, NULL);
    g_output_stream_close(pipe, NULL, NULL);
}

static void trial_started(GObject *stream, GAsyncResult *result, gpointer data) {
    GtkWidget *page = data;
    Displays *displays = g_object_get_data(G_OBJECT(page), "displays");
    g_autofree char *line = g_data_input_stream_read_line_finish(
        G_DATA_INPUT_STREAM(stream), result, NULL, NULL);
    GtkRoot *root = gtk_widget_get_root(page);
    if (root && g_strcmp0(line, "ready") == 0) {
        /* Wayfire keeps the previous window size after a scale change. */
        GdkSurface *surface = gtk_native_get_surface(GTK_NATIVE(root));
        GdkMonitor *monitor = gdk_display_get_monitor_at_surface(gdk_display_get_default(), surface);
        if (monitor) {
            GdkRectangle bounds;
            gdk_monitor_get_geometry(monitor, &bounds);
            if (bounds.width < gtk_widget_get_width(GTK_WIDGET(root)) + 100 ||
                bounds.height < gtk_widget_get_height(GTK_WIDGET(root)) + 100)
                gtk_window_maximize(GTK_WINDOW(root));
        }
        g_autoptr(GtkAlertDialog) dialog = gtk_alert_dialog_new("Оставить настройки экрана?");
        const char *buttons[] = { "Вернуть", "Оставить", NULL };
        gtk_alert_dialog_set_detail(dialog, "Через 15 секунд прежние параметры вернутся автоматически.");
        gtk_alert_dialog_set_buttons(dialog, buttons);
        gtk_alert_dialog_set_cancel_button(dialog, 0);
        gtk_alert_dialog_set_default_button(dialog, 0);
        displays->confirm = g_cancellable_new();
        gtk_alert_dialog_choose(dialog, GTK_WINDOW(root), displays->confirm,
            trial_answer, g_object_ref(page));
    } else {
        g_output_stream_close(g_subprocess_get_stdin_pipe(displays->trial), NULL, NULL);
    }
    g_subprocess_wait_async(displays->trial, NULL, trial_finished, page);
}

static void preview(Displays *displays, const char *output, const char *key, const char *value) {
    if (displays->trial || displays->loading) return;
    displays->trial = g_subprocess_new(G_SUBPROCESS_FLAGS_STDIN_PIPE | G_SUBPROCESS_FLAGS_STDOUT_PIPE,
        NULL, "plume-displays", "try", output, key, value, NULL);
    if (!displays->trial) {
        status(displays, "Служба настройки дисплеев недоступна");
        return;
    }
    gtk_widget_set_sensitive(displays->box, FALSE);
    status(displays, "Проверка нового режима…");
    g_autoptr(GDataInputStream) stream = g_data_input_stream_new(
        g_subprocess_get_stdout_pipe(displays->trial));
    g_data_input_stream_read_line_async(stream, G_PRIORITY_DEFAULT, NULL,
        trial_started, g_object_ref(displays->page));
}

static void apply_mode(GtkButton *button, gpointer data) {
    (void)button;
    Selection *selection = data;
    guint index = gtk_drop_down_get_selected(GTK_DROP_DOWN(selection->rate));
    if (index >= selection->rates->len) return;
    Mode mode = g_array_index(selection->rates, Mode, index);
    g_autofree char *value = g_strdup_printf("%dx%d@%d.%03dHz", mode.width, mode.height,
        mode.mhz / 1000, mode.mhz % 1000);
    preview(selection->displays, selection->output, "mode", value);
}

static gboolean same_size(Mode a, Mode b) {
    return a.width == b.width && a.height == b.height;
}

static void rate_changed(GObject *object, GParamSpec *spec, gpointer data) {
    (void)object; (void)spec;
    Selection *s = data;
    guint index = gtk_drop_down_get_selected(GTK_DROP_DOWN(s->rate));
    gboolean changed = FALSE;
    if (index < s->rates->len) {
        Mode mode = g_array_index(s->rates, Mode, index);
        changed = !same_size(mode, s->current) || mode.mhz != s->current.mhz;
    }
    gtk_widget_set_sensitive(s->apply, changed);
}

static void size_changed(GObject *object, GParamSpec *spec, gpointer data) {
    (void)object; (void)spec;
    Selection *s = data;
    guint index = gtk_drop_down_get_selected(GTK_DROP_DOWN(s->size));
    if (index >= s->resolutions->len) return;
    Mode size = g_array_index(s->resolutions, Mode, index);
    g_autoptr(GtkStringList) rates = gtk_string_list_new(NULL);
    g_array_set_size(s->rates, 0);
    guint selected = 0;
    for (guint i = 0; i < s->modes->len; i++) {
        Mode mode = g_array_index(s->modes, Mode, i);
        if (!same_size(mode, size)) continue;
        g_autofree char *text = g_strdup_printf("%g Гц", mode.mhz / 1000.0);
        gtk_string_list_append(rates, text);
        if (mode.mhz == s->current.mhz) selected = s->rates->len;
        g_array_append_val(s->rates, mode);
    }
    gtk_drop_down_set_model(GTK_DROP_DOWN(s->rate), G_LIST_MODEL(rates));
    gtk_drop_down_set_selected(GTK_DROP_DOWN(s->rate), selected);
    rate_changed(NULL, NULL, s);
}

static void mode_controls(GtkWidget *card, Selection *s, int *values, gsize count) {
    GtkStringList *sizes = gtk_string_list_new(NULL);
    guint selected = 0;
    for (gsize i = 0; i + 2 < count; i += 3) {
        Mode mode = { values[i], values[i + 1], values[i + 2] };
        g_array_append_val(s->modes, mode);
        guint j = 0;
        while (j < s->resolutions->len &&
            !same_size(g_array_index(s->resolutions, Mode, j), mode)) j++;
        if (j == s->resolutions->len) {
            g_array_append_val(s->resolutions, mode);
            g_autofree char *text = g_strdup_printf("%d × %d", mode.width, mode.height);
            gtk_string_list_append(sizes, text);
        }
        if (same_size(mode, s->current)) selected = j;
    }
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    s->size = gtk_drop_down_new(G_LIST_MODEL(sizes), NULL);
    gtk_drop_down_set_selected(GTK_DROP_DOWN(s->size), selected);
    s->rate = gtk_drop_down_new(NULL, NULL);
    gtk_widget_set_hexpand(s->size, TRUE);
    gtk_widget_set_hexpand(s->rate, TRUE);
    gtk_accessible_update_property(GTK_ACCESSIBLE(s->size), GTK_ACCESSIBLE_PROPERTY_LABEL, "Разрешение", -1);
    gtk_accessible_update_property(GTK_ACCESSIBLE(s->rate), GTK_ACCESSIBLE_PROPERTY_LABEL, "Частота", -1);
    s->apply = gtk_button_new_with_label("Применить");
    gtk_widget_add_css_class(s->apply, "ps-btn-primary");
    gtk_box_append(GTK_BOX(row), s->size);
    gtk_box_append(GTK_BOX(row), s->rate);
    gtk_box_append(GTK_BOX(row), s->apply);
    gtk_box_append(GTK_BOX(card), row);
    g_signal_connect(s->size, "notify::selected", G_CALLBACK(size_changed), s);
    g_signal_connect(s->rate, "notify::selected", G_CALLBACK(rate_changed), s);
    g_signal_connect(s->apply, "clicked", G_CALLBACK(apply_mode), s);
    size_changed(NULL, NULL, s);
}

static void apply_scale(GtkButton *button, gpointer data) {
    Selection *s = data;
    const char *scale = g_object_get_data(G_OBJECT(button), "scale");
    preview(s->displays, s->output, "scale", scale);
}

static const char *const transforms[] = {
    "normal", "90", "180", "270", "flipped", "flipped-90", "flipped-180", "flipped-270"
};

static void transform_changed(GObject *dropdown, GParamSpec *spec, gpointer data) {
    (void)spec;
    Selection *s = data;
    guint index = gtk_drop_down_get_selected(GTK_DROP_DOWN(dropdown));
    if (index < G_N_ELEMENTS(transforms))
        preview(s->displays, s->output, "transform", transforms[index]);
}

static void toggle_output(GtkButton *button, gpointer data) {
    const char *name = g_object_get_data(G_OBJECT(button), "output");
    const char *value = g_object_get_data(G_OBJECT(button), "enabled");
    preview(data, name, "enabled", value);
}

static void output_button(Displays *displays, GtkWidget *card, const char *name, gboolean enabled) {
    GtkWidget *button = gtk_button_new_with_label(enabled ? "Выключить" : "Включить");
    gtk_widget_add_css_class(button, "ps-btn");
    gtk_widget_set_valign(button, GTK_ALIGN_CENTER);
    g_object_set_data_full(G_OBJECT(button), "output", g_strdup(name), g_free);
    g_object_set_data(G_OBJECT(button), "enabled", enabled ? "off" : "on");
    g_signal_connect(button, "clicked", G_CALLBACK(toggle_output), displays);
    gtk_box_append(GTK_BOX(gtk_widget_get_first_child(card)), button);
}

static GtkWidget *output_card(const char *name, const char *subtitle) {
    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 16);
    gtk_widget_add_css_class(card, "ps-card");
    GtkWidget *head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 12);
    GtkWidget *icon = gtk_image_new_from_icon_name("video-display-symbolic");
    gtk_image_set_pixel_size(GTK_IMAGE(icon), 24);
    gtk_widget_add_css_class(icon, "ps-tool-icon");
    gtk_box_append(GTK_BOX(head), icon);
    GtkWidget *labels = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_widget_set_hexpand(labels, TRUE);
    GtkWidget *title = plume_label(name, "ps-card-title");
    gtk_label_set_ellipsize(GTK_LABEL(title), PANGO_ELLIPSIZE_END);
    gtk_box_append(GTK_BOX(labels), title);
    GtkWidget *detail = plume_label(subtitle, "ps-muted");
    gtk_label_set_wrap(GTK_LABEL(detail), TRUE);
    gtk_box_append(GTK_BOX(labels), detail);
    gtk_box_append(GTK_BOX(head), labels);
    gtk_box_append(GTK_BOX(card), head);
    return card;
}

static void append_output(Displays *displays, GKeyFile *info, const char *group, guint active_count) {
    g_autofree char *name = g_key_file_get_string(info, group, "name", NULL);
    if (!name || !*name) return;
    g_autofree char *model = g_key_file_get_string(info, group, "title", NULL);
    g_autofree char *title = model && *model ? g_strdup_printf("%s · %s", model, name) : g_strdup(name);
    if (!g_key_file_get_boolean(info, group, "enabled", NULL)) {
        GtkWidget *card = output_card(title, "Выключен");
        output_button(displays, card, name, FALSE);
        gtk_box_append(GTK_BOX(displays->list), card);
        return;
    }
    double scale = g_key_file_get_double(info, group, "scale", NULL);
    gsize length = 0;
    g_autofree int *values = g_key_file_get_integer_list(info, group, "current", &length, NULL);
    Mode current = { 0 };
    if (length == 3) current = (Mode){ values[0], values[1], values[2] };
    g_autoptr(GString) text = g_string_new(NULL);
    if (current.width) g_string_append_printf(text, "%d × %d  ·  ", current.width, current.height);
    if (current.mhz) g_string_append_printf(text, "%g Гц  ·  ", current.mhz / 1000.0);
    g_string_append_printf(text, "Масштаб %.0f%%", scale * 100);
    GtkWidget *card = output_card(title, text->str);
    if (active_count > 1) output_button(displays, card, name, TRUE);
    gtk_box_append(GTK_BOX(displays->list), card);
    Selection *s = g_new0(Selection, 1);
    s->current = current;
    s->displays = displays;
    s->output = g_steal_pointer(&name);
    s->modes = g_array_new(FALSE, FALSE, sizeof(Mode));
    s->resolutions = g_array_new(FALSE, FALSE, sizeof(Mode));
    s->rates = g_array_new(FALSE, FALSE, sizeof(Mode));
    g_object_set_data_full(G_OBJECT(card), "selection", s, free_selection);
    g_autofree int *modes = g_key_file_get_integer_list(info, group, "modes", &length, NULL);
    if (current.mhz && modes && length >= 3) mode_controls(card, s, modes, length);

    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *label = plume_label("Масштаб", "ps-card-title");
    gtk_widget_set_hexpand(label, TRUE);
    gtk_box_append(GTK_BOX(row), label);
    const char *scales[] = { "1", "1.25", "1.5", "1.75", "2" };
    for (guint i = 0; i < G_N_ELEMENTS(scales); i++) {
        double value = g_ascii_strtod(scales[i], NULL);
        gboolean active = ABS(scale - value) < 0.01;
        g_autofree char *percent = g_strdup_printf("%.0f%%", value * 100);
        GtkWidget *button = gtk_button_new_with_label(percent);
        gtk_widget_add_css_class(button, "ps-btn");
        if (active) gtk_widget_add_css_class(button, "ps-choice");
        gtk_accessible_update_state(GTK_ACCESSIBLE(button), GTK_ACCESSIBLE_STATE_PRESSED,
            active ? GTK_ACCESSIBLE_TRISTATE_TRUE : GTK_ACCESSIBLE_TRISTATE_FALSE, -1);
        g_object_set_data(G_OBJECT(button), "scale", (gpointer)scales[i]);
        if (!active) g_signal_connect(button, "clicked", G_CALLBACK(apply_scale), s);
        gtk_box_append(GTK_BOX(row), button);
    }
    gtk_box_append(GTK_BOX(card), row);

    const char *angles[] = { "Обычная", "90°", "180°", "270°", "Зеркально",
        "Зеркально, 90°", "Зеркально, 180°", "Зеркально, 270°", NULL };
    g_autofree char *transform = g_key_file_get_string(info, group, "transform", NULL);
    GtkWidget *rotation = gtk_drop_down_new_from_strings(angles);
    for (guint i = 0; i < G_N_ELEMENTS(transforms); i++)
        if (g_strcmp0(transform, transforms[i]) == 0)
            gtk_drop_down_set_selected(GTK_DROP_DOWN(rotation), i);
    g_signal_connect(rotation, "notify::selected", G_CALLBACK(transform_changed), s);
    row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    label = plume_label("Ориентация", "ps-card-title");
    gtk_label_set_mnemonic_widget(GTK_LABEL(label), rotation);
    gtk_widget_set_hexpand(label, TRUE);
    gtk_box_append(GTK_BOX(row), label);
    gtk_box_append(GTK_BOX(row), rotation);
    gtk_box_append(GTK_BOX(card), row);
}

static void listed(const char *output, gpointer data) {
    Displays *displays = data;
    displays->loading = FALSE;
    if (displays->dirty) {
        plume_display_refresh(displays->page);
        return;
    }
    GtkWidget *child;
    while ((child = gtk_widget_get_first_child(displays->list)))
        gtk_box_remove(GTK_BOX(displays->list), child);
    g_autoptr(GKeyFile) info = g_key_file_new();
    gsize count = 0;
    if (output && g_key_file_load_from_data(info, output, -1, G_KEY_FILE_NONE, NULL)) {
        g_auto(GStrv) groups = g_key_file_get_groups(info, &count);
        guint active = 0;
        for (guint i = 0; groups[i]; i++)
            if (g_key_file_get_boolean(info, groups[i], "enabled", NULL)) active++;
        for (guint i = 0; groups[i]; i++) append_output(displays, info, groups[i], active);
    }
    if (!gtk_widget_get_first_child(displays->list)) {
        GListModel *monitors = gdk_display_get_monitors(gdk_display_get_default());
        for (guint i = 0; i < g_list_model_get_n_items(monitors); i++) {
            g_autoptr(GdkMonitor) monitor = g_list_model_get_item(monitors, i);
            const char *model = gdk_monitor_get_model(monitor);
            GdkRectangle geometry;
            gdk_monitor_get_geometry(monitor, &geometry);
            g_autofree char *detail = g_strdup_printf("%d × %d  ·  Только просмотр",
                geometry.width, geometry.height);
            gtk_box_append(GTK_BOX(displays->list), output_card(model ? model : "Экран", detail));
        }
        status(displays, "Не удалось получить режимы экрана. Проверь установку wlr-randr.");
    }
    gtk_widget_set_visible(displays->save, count > 1 && g_strcmp0(g_getenv("PLUME_NESTED"), "1"));
    gtk_widget_set_sensitive(displays->list, TRUE);
}

void plume_display_refresh(GtkWidget *page) {
    Displays *displays = g_object_get_data(G_OBJECT(page), "displays");
    if (displays->trial) return;
    if (displays->loading) {
        displays->dirty = TRUE;
        return;
    }
    displays->loading = TRUE;
    displays->dirty = FALSE;
    gtk_widget_set_sensitive(displays->list, FALSE);
    plume_query(page, (const char *[]){"plume-displays", "list", NULL}, listed, displays);
}

static void monitors_changed(GListModel *monitors, guint position, guint removed,
    guint added, gpointer data) {
    (void)monitors; (void)position; (void)removed; (void)added;
    plume_display_refresh(data);
}

static void saved(const char *output, gpointer data) {
    Displays *displays = data;
    status(displays, output ? "Расположение сохранено" : "Не удалось сохранить расположение");
    gtk_widget_set_sensitive(displays->save, TRUE);
    plume_display_refresh(displays->page);
}

static void save_layout(GtkButton *button, gpointer data) {
    gtk_widget_set_sensitive(GTK_WIDGET(button), FALSE);
    plume_query(GTK_WIDGET(button), (const char *[]){"plume-displays", "save", NULL}, saved, data);
}

static void launch_layout(GtkButton *button, gpointer data) {
    (void)button;
    if (!plume_start("wdisplays", NULL)) status(data, "Для расположения экранов установи wdisplays");
}

GtkWidget *plume_display_page(void) {
    Displays *displays = g_new0(Displays, 1);
    displays->page = gtk_scrolled_window_new();
    g_object_set_data_full(G_OBJECT(displays->page), "displays", displays, free_displays);
    displays->box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 16);
    gtk_widget_add_css_class(displays->box, "ps-page");
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(displays->page), displays->box);

    GtkWidget *head = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *title = plume_label("Дисплеи", "ps-title");
    gtk_widget_set_hexpand(title, TRUE);
    gtk_box_append(GTK_BOX(head), title);
    GtkWidget *refresh = plume_icon_button("view-refresh-symbolic", "Обновить");
    g_signal_connect_swapped(refresh, "clicked", G_CALLBACK(plume_display_refresh), displays->page);
    gtk_box_append(GTK_BOX(head), refresh);
    displays->layout = gtk_button_new_with_label("Расположить экраны…");
    gtk_widget_add_css_class(displays->layout, "ps-btn");
    g_signal_connect(displays->layout, "clicked", G_CALLBACK(launch_layout), displays);
    gtk_box_append(GTK_BOX(head), displays->layout);
    gtk_box_append(GTK_BOX(displays->box), head);
    displays->list = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_box_append(GTK_BOX(displays->box), displays->list);
    displays->save = gtk_button_new_with_label("Запомнить расположение");
    gtk_widget_set_halign(displays->save, GTK_ALIGN_END);
    gtk_widget_add_css_class(displays->save, "ps-btn");
    gtk_widget_set_visible(displays->save, FALSE);
    g_signal_connect(displays->save, "clicked", G_CALLBACK(save_layout), displays);
    gtk_box_append(GTK_BOX(displays->box), displays->save);
    displays->status = plume_label(NULL, "ps-muted");
    gtk_label_set_wrap(GTK_LABEL(displays->status), TRUE);
    gtk_box_append(GTK_BOX(displays->box), displays->status);
    GListModel *monitors = gdk_display_get_monitors(gdk_display_get_default());
    g_signal_connect_object(monitors, "items-changed", G_CALLBACK(monitors_changed), displays->page, 0);
    return displays->page;
}
