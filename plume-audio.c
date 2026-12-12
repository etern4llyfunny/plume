#include <gtk/gtk.h>
#include <gtk4-layer-shell.h>
#include <string.h>

typedef struct {
    char *name;
    char *description;
} AudioDevice;

typedef struct AudioGroup AudioGroup;

typedef struct {
    GtkWidget *win;
    GtkWidget *card;
    GtkWidget *status;
    AudioGroup *output;
    AudioGroup *input;
    GtkWidget *bright_box;
    GtkWidget *bright_scale;
    GtkWidget *bright_value;
    gboolean updating;
} State;

struct AudioGroup {
    State *state;
    gboolean source;
    GtkWidget *devices;
    GtkWidget *volume;
    GtkWidget *value;
    GtkWidget *mute;
    GPtrArray *items;
    char *current_name;
    gboolean muted;
    guint volume_timer;
};

static void audio_device_free(gpointer data) {
    AudioDevice *device = data;
    g_free(device->name);
    g_free(device->description);
    g_free(device);
}

static char *pactl_capture(const char *const argv[], gboolean *successful) {
    if (successful) *successful = FALSE;
    GError *error = NULL;
    GSubprocessLauncher *launcher = g_subprocess_launcher_new(
        G_SUBPROCESS_FLAGS_STDOUT_PIPE | G_SUBPROCESS_FLAGS_STDERR_PIPE);
    g_subprocess_launcher_setenv(launcher, "LC_ALL", "C", TRUE);
    GSubprocess *process = g_subprocess_launcher_spawnv(launcher, argv, &error);
    g_object_unref(launcher);
    if (!process) {
        g_clear_error(&error);
        return NULL;
    }

    char *output = NULL;
    char *errors = NULL;
    gboolean received = g_subprocess_communicate_utf8(process, NULL, NULL,
        &output, &errors, &error);
    gboolean ok = received && g_subprocess_get_successful(process);
    if (successful) *successful = ok;
    if (!ok) {
        g_free(output);
        output = NULL;
    }
    g_free(errors);
    g_clear_error(&error);
    g_object_unref(process);
    return output;
}

static gboolean pactl_run(const char *const argv[]) {
    gboolean ok = FALSE;
    char *output = pactl_capture(argv, &ok);
    g_free(output);
    return ok;
}

static void add_device(GPtrArray *items, AudioDevice *device, gboolean source,
    gboolean monitor) {
    if (!device) return;
    if (device->name && (!source || (!monitor &&
        !g_str_has_suffix(device->name, ".monitor")))) {
        if (!device->description) device->description = g_strdup(device->name);
        g_ptr_array_add(items, device);
    } else {
        audio_device_free(device);
    }
}

static GPtrArray *list_devices(gboolean source) {
    const char *const argv[] = { "pactl", "list",
        source ? "sources" : "sinks", NULL };
    char *output = pactl_capture(argv, NULL);
    if (!output) return NULL;

    GPtrArray *items = g_ptr_array_new_with_free_func(audio_device_free);
    char **lines = g_strsplit(output, "\n", -1);
    AudioDevice *device = NULL;
    gboolean monitor = FALSE;
    for (guint i = 0; lines[i]; i++) {
        char *line = g_strstrip(lines[i]);
        if (g_str_has_prefix(line, source ? "Source #" : "Sink #")) {
            add_device(items, device, source, monitor);
            device = g_new0(AudioDevice, 1);
            monitor = FALSE;
        } else if (device && g_str_has_prefix(line, "Name: ")) {
            g_free(device->name);
            device->name = g_strdup(line + strlen("Name: "));
        } else if (device && g_str_has_prefix(line, "Description: ")) {
            g_free(device->description);
            device->description = g_strdup(line + strlen("Description: "));
        } else if (device && source &&
            g_str_has_prefix(line, "Monitor of Sink: ")) {
            monitor = g_strcmp0(line + strlen("Monitor of Sink: "), "n/a") != 0;
        }
    }
    add_device(items, device, source, monitor);
    g_strfreev(lines);
    g_free(output);
    return items;
}

static char *get_default_device(gboolean source) {
    const char *const argv[] = { "pactl",
        source ? "get-default-source" : "get-default-sink", NULL };
    char *name = pactl_capture(argv, NULL);
    if (name) g_strstrip(name);
    return name;
}

static int get_volume(const char *name, gboolean source) {
    const char *const argv[] = { "pactl",
        source ? "get-source-volume" : "get-sink-volume", name, NULL };
    char *output = pactl_capture(argv, NULL);
    if (!output) return -1;
    int result = -1;
    for (char *p = output; *p; p++) {
        if (*p != '%') continue;
        char *start = p;
        while (start > output && g_ascii_isdigit(start[-1])) start--;
        if (start < p) result = CLAMP(atoi(start), 0, 150);
        break;
    }
    g_free(output);
    return result;
}

static gboolean get_muted(const char *name, gboolean source) {
    const char *const argv[] = { "pactl",
        source ? "get-source-mute" : "get-sink-mute", name, NULL };
    char *output = pactl_capture(argv, NULL);
    gboolean muted = output && strstr(output, "yes") != NULL;
    g_free(output);
    return muted;
}

static void set_status(State *state, const char *message) {
    gtk_label_set_text(GTK_LABEL(state->status), message);
    gtk_widget_set_visible(state->status, message && *message);
}

static gboolean apply_volume(gpointer user_data) {
    AudioGroup *group = user_data;
    group->volume_timer = 0;
    if (!group->current_name) return G_SOURCE_REMOVE;
    char value[16];
    g_snprintf(value, sizeof(value), "%.0f%%",
        gtk_range_get_value(GTK_RANGE(group->volume)));
    const char *const argv[] = { "pactl",
        group->source ? "set-source-volume" : "set-sink-volume",
        group->current_name, value, NULL };
    if (!pactl_run(argv)) set_status(group->state, "Не удалось изменить громкость.");
    else set_status(group->state, NULL);
    return G_SOURCE_REMOVE;
}

static void on_volume_changed(GtkRange *range, gpointer user_data) {
    AudioGroup *group = user_data;
    if (group->state->updating) return;
    char *text = g_strdup_printf("%.0f%%", gtk_range_get_value(range));
    gtk_label_set_text(GTK_LABEL(group->value), text);
    g_free(text);
    if (group->volume_timer) g_source_remove(group->volume_timer);
    group->volume_timer = g_timeout_add(120, apply_volume, group);
}

static void update_mute_label(AudioGroup *group) {
    gtk_button_set_label(GTK_BUTTON(group->mute), group->source
        ? (group->muted ? "Включить микрофон" : "Выключить микрофон")
        : (group->muted ? "Включить звук" : "Выключить звук"));
}

static void on_mute_clicked(GtkButton *button, gpointer user_data) {
    (void)button;
    AudioGroup *group = user_data;
    if (!group->current_name) return;
    const char *const argv[] = { "pactl",
        group->source ? "set-source-mute" : "set-sink-mute",
        group->current_name, group->muted ? "0" : "1", NULL };
    if (!pactl_run(argv)) {
        set_status(group->state, "Не удалось изменить состояние звука.");
        return;
    }
    group->muted = !group->muted;
    update_mute_label(group);
    set_status(group->state, NULL);
}

static void move_streams(gboolean source, const char *device_name) {
    const char *const list_argv[] = { "pactl", "list", "short",
        source ? "source-outputs" : "sink-inputs", NULL };
    char *output = pactl_capture(list_argv, NULL);
    if (!output) return;
    char **lines = g_strsplit(output, "\n", -1);
    for (guint i = 0; lines[i]; i++) {
        char *end = lines[i];
        while (g_ascii_isdigit(*end)) end++;
        if (end == lines[i] || *end != '\t') continue;
        *end = '\0';
        const char *const move_argv[] = { "pactl",
            source ? "move-source-output" : "move-sink-input",
            lines[i], device_name, NULL };
        pactl_run(move_argv);
    }
    g_strfreev(lines);
    g_free(output);
}

static void refresh_group(AudioGroup *group) {
    State *state = group->state;
    if (group->volume_timer) {
        g_source_remove(group->volume_timer);
        group->volume_timer = 0;
    }
    GPtrArray *items = list_devices(group->source);
    char *default_name = get_default_device(group->source);
    GtkStringList *model = gtk_string_list_new(NULL);
    guint selected = GTK_INVALID_LIST_POSITION;
    if (items) {
        for (guint i = 0; i < items->len; i++) {
            AudioDevice *device = g_ptr_array_index(items, i);
            char *label = NULL;
            if (g_utf8_strlen(device->description, -1) > 44) {
                char *short_name = g_utf8_substring(device->description, 0, 44);
                label = g_strconcat(short_name, "…", NULL);
                g_free(short_name);
            } else {
                label = g_strdup(device->description);
            }
            gtk_string_list_append(model, label);
            g_free(label);
            if (g_strcmp0(device->name, default_name) == 0) selected = i;
        }
    }
    state->updating = TRUE;
    gtk_drop_down_set_model(GTK_DROP_DOWN(group->devices), G_LIST_MODEL(model));
    gtk_drop_down_set_selected(GTK_DROP_DOWN(group->devices), selected);
    gtk_widget_set_sensitive(group->devices, items && items->len > 0);
    g_object_unref(model);
    if (group->items) g_ptr_array_unref(group->items);
    group->items = items;
    g_free(group->current_name);
    group->current_name = selected != GTK_INVALID_LIST_POSITION
        ? g_strdup(((AudioDevice *)g_ptr_array_index(items, selected))->name) : NULL;
    gtk_widget_set_tooltip_text(group->devices,
        group->current_name
            ? ((AudioDevice *)g_ptr_array_index(items, selected))->description : NULL);
    int volume = group->current_name
        ? get_volume(group->current_name, group->source) : -1;
    group->muted = group->current_name
        ? get_muted(group->current_name, group->source) : FALSE;
    gtk_widget_set_sensitive(group->volume, volume >= 0);
    gtk_widget_set_sensitive(group->mute, group->current_name != NULL);
    if (volume >= 0) gtk_range_set_value(GTK_RANGE(group->volume), volume);
    char *value = volume >= 0 ? g_strdup_printf("%d%%", volume) : g_strdup("—");
    gtk_label_set_text(GTK_LABEL(group->value), value);
    update_mute_label(group);
    state->updating = FALSE;
    g_free(value);
    g_free(default_name);
}

static void on_device_changed(GObject *object, GParamSpec *pspec,
    gpointer user_data) {
    (void)pspec;
    AudioGroup *group = user_data;
    if (group->state->updating || !group->items) return;
    guint selected = gtk_drop_down_get_selected(GTK_DROP_DOWN(object));
    if (selected >= group->items->len) return;
    AudioDevice *device = g_ptr_array_index(group->items, selected);
    if (g_strcmp0(device->name, group->current_name) == 0) return;
    if (group->volume_timer) {
        g_source_remove(group->volume_timer);
        group->volume_timer = 0;
        apply_volume(group);
    }
    const char *const argv[] = { "pactl",
        group->source ? "set-default-source" : "set-default-sink",
        device->name, NULL };
    if (!pactl_run(argv)) {
        set_status(group->state, "Не удалось выбрать устройство.");
        refresh_group(group);
        return;
    }
    move_streams(group->source, device->name);
    refresh_group(group);
    set_status(group->state, NULL);
}

static AudioGroup *make_group(State *state, GtkWidget *parent,
    gboolean source) {
    AudioGroup *group = g_new0(AudioGroup, 1);
    group->state = state;
    group->source = source;

    GtkWidget *section = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(section, "audio-section");
    gtk_box_append(GTK_BOX(parent), section);
    GtkWidget *title = gtk_label_new(source ? "Микрофон" : "Динамики");
    gtk_widget_add_css_class(title, "audio-title");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    gtk_box_append(GTK_BOX(section), title);

    group->devices = gtk_drop_down_new(NULL, NULL);
    gtk_widget_set_hexpand(group->devices, TRUE);
    gtk_box_append(GTK_BOX(section), group->devices);
    g_signal_connect(group->devices, "notify::selected",
        G_CALLBACK(on_device_changed), group);

    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_box_append(GTK_BOX(section), row);
    group->volume = gtk_scale_new_with_range(GTK_ORIENTATION_HORIZONTAL, 0, 150, 1);
    gtk_widget_add_css_class(group->volume, "audio-volume");
    gtk_scale_set_draw_value(GTK_SCALE(group->volume), FALSE);
    gtk_widget_set_hexpand(group->volume, TRUE);
    gtk_box_append(GTK_BOX(row), group->volume);
    g_signal_connect(group->volume, "value-changed",
        G_CALLBACK(on_volume_changed), group);
    group->value = gtk_label_new("—");
    gtk_widget_add_css_class(group->value, "audio-value");
    gtk_box_append(GTK_BOX(row), group->value);
    group->mute = gtk_button_new_with_label(source
        ? "Выключить микрофон" : "Выключить звук");
    gtk_widget_add_css_class(group->mute, "audio-mute");
    gtk_box_append(GTK_BOX(section), group->mute);
    g_signal_connect(group->mute, "clicked", G_CALLBACK(on_mute_clicked), group);
    return group;
}

static void refresh_brightness(State *state) {
    if (!state->bright_box) return;
    const char *const argv[] = { "brightnessctl", "-m", NULL };
    gboolean ok = FALSE;
    char *out = pactl_capture(argv, &ok);
    if (!ok || !out || !*out) {
        gtk_widget_set_visible(state->bright_box, FALSE);
        g_free(out);
        return;
    }
    int pct = -1;
    char **parts = g_strsplit(out, ",", -1);
    if (parts[0] && parts[1] && parts[2] && parts[3]) pct = atoi(parts[3]);
    g_strfreev(parts);
    g_free(out);
    if (pct < 0) {
        gtk_widget_set_visible(state->bright_box, FALSE);
        return;
    }
    state->updating = TRUE;
    gtk_range_set_value(GTK_RANGE(state->bright_scale), CLAMP(pct, 1, 100));
    char buf[16];
    g_snprintf(buf, sizeof(buf), "%d%%", CLAMP(pct, 1, 100));
    gtk_label_set_text(GTK_LABEL(state->bright_value), buf);
    state->updating = FALSE;
    gtk_widget_set_visible(state->bright_box, TRUE);
}

static void on_brightness_changed(GtkRange *range, gpointer user_data) {
    State *state = user_data;
    if (state->updating) return;
    int val = (int)gtk_range_get_value(range);
    char val_str[16];
    g_snprintf(val_str, sizeof(val_str), "%d%%", val);
    gtk_label_set_text(GTK_LABEL(state->bright_value), val_str);
    const char *const argv[] = { "brightnessctl", "set", val_str, NULL };
    pactl_run(argv);
}

static void refresh_audio(State *state) {
    refresh_group(state->output);
    refresh_group(state->input);
    refresh_brightness(state);
    if (!state->output->items && !state->input->items)
        set_status(state, "Звуковая служба недоступна.");
    else set_status(state, NULL);
}

static void on_refresh_clicked(GtkButton *button, gpointer user_data) {
    (void)button;
    refresh_audio(user_data);
}

static gboolean on_key_pressed(GtkEventControllerKey *controller, guint keyval,
    guint keycode, GdkModifierType modifiers, gpointer user_data) {
    (void)controller; (void)keycode; (void)modifiers;
    if (keyval == GDK_KEY_Escape) {
        gtk_window_close(GTK_WINDOW(((State *)user_data)->win));
        return TRUE;
    }
    return FALSE;
}

static gboolean on_close_request(GtkWindow *window, gpointer user_data) {
    (void)window;
    State *state = user_data;
    AudioGroup *groups[] = { state->output, state->input };
    for (guint i = 0; i < G_N_ELEMENTS(groups); i++) {
        AudioGroup *group = groups[i];
        if (!group || !group->volume_timer) continue;
        g_source_remove(group->volume_timer);
        group->volume_timer = 0;
        apply_volume(group);
    }
    return FALSE;
}

static void on_backdrop_released(GtkGestureClick *gesture, int presses,
    double x, double y, gpointer user_data) {
    (void)gesture; (void)presses; (void)x; (void)y;
    gtk_window_close(GTK_WINDOW(((State *)user_data)->win));
}

static void position_window(State *state) {
    char *path = g_build_filename(g_get_user_config_dir(), "plume", "panel.ini", NULL);
    char *content = NULL;
    char *position = g_strdup("top");
    if (g_file_get_contents(path, &content, NULL, NULL)) {
        char **lines = g_strsplit(content, "\n", -1);
        for (guint i = 0; lines[i]; i++) {
            if (!g_str_has_prefix(lines[i], "position=")) continue;
            const char *value = lines[i] + strlen("position=");
            if (g_str_equal(value, "top") || g_str_equal(value, "bottom") ||
                g_str_equal(value, "left") || g_str_equal(value, "right")) {
                g_free(position);
                position = g_strdup(value);
            }
        }
        g_strfreev(lines);
    }
    gboolean bottom = g_str_equal(position, "bottom") ||
        g_str_equal(position, "left") || g_str_equal(position, "right");
    gboolean left = g_str_equal(position, "left");
    gtk_widget_set_halign(state->card, left ? GTK_ALIGN_START : GTK_ALIGN_END);
    gtk_widget_set_valign(state->card, bottom ? GTK_ALIGN_END : GTK_ALIGN_START);
    gtk_widget_set_margin_top(state->card, bottom ? 0 : 8);
    gtk_widget_set_margin_bottom(state->card, bottom ? 8 : 0);
    gtk_widget_set_margin_start(state->card, left ? 8 : 0);
    gtk_widget_set_margin_end(state->card, left ? 0 : 8);
    g_free(position);
    g_free(content);
    g_free(path);
}

static void on_activate(GtkApplication *app, gpointer user_data) {
    State *state = user_data;
    if (state->win) {
        refresh_audio(state);
        gtk_window_present(GTK_WINDOW(state->win));
        return;
    }
    gboolean light = FALSE;
    char accent[8] = "#2f7fe6";
    char *theme_path = g_build_filename(g_get_user_config_dir(), "plume", "theme.ini", NULL);
    char *theme = NULL;
    if (g_file_get_contents(theme_path, &theme, NULL, NULL)) {
        char **lines = g_strsplit(theme, "\n", -1);
        for (guint i = 0; lines[i]; i++) {
            if (g_str_equal(lines[i], "mode=light")) light = TRUE;
            if (g_str_has_prefix(lines[i], "accent=") &&
                strlen(lines[i] + 7) == 7 && lines[i][7] == '#')
                g_strlcpy(accent, lines[i] + 7, sizeof(accent));
        }
        g_strfreev(lines);
    }
    g_free(theme);
    g_free(theme_path);

    GtkCssProvider *css = gtk_css_provider_new();
    char *style = g_strdup_printf(
        "window.audio-popup { background: transparent; }"
        "box.audio-card { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 10px; padding: 14px; min-width: 330px;"
        " font-family: 'Onest', 'Sora', sans-serif; }"
        "label.audio-heading { font-size: 16px; font-weight: 700; }"
        "box.audio-section { background: %s; border: 1px solid %s;"
        " border-radius: 8px; padding: 12px; }"
        "label.audio-title { font-weight: 700; }"
        "label.audio-value { min-width: 46px; color: %s; }"
        "label.audio-status { color: %s; font-size: 12px; }"
        "button.audio-mute { background: %s; color: %s; border: 1px solid %s;"
        " border-radius: 6px; padding: 6px 10px; }"
        "button.audio-mute:hover { border-color: %s; }"
        "scale.audio-volume trough { min-height: 6px; border: none;"
        " border-radius: 4px; background-color: %s; background-image: none;"
        " box-shadow: none; }"
        "scale.audio-volume trough highlight { background-color: %s;"
        " background-image: none; border-radius: 4px; box-shadow: none; }"
        "scale.audio-volume trough slider { min-width: 14px; min-height: 14px;"
        " border-radius: 100px; background-color: %s; background-image: none;"
        " border: 2px solid %s; box-shadow: none; outline: none; }",
        light ? "#f3f5f9" : "#171a21",
        light ? "#171c26" : "#edf0f5",
        light ? "#cdd5e2" : "#2b3342",
        light ? "#e8ecf3" : "#1c212b",
        light ? "#cdd5e2" : "#2b3342",
        light ? "#434d5e" : "#cfd5df",
        light ? "#667185" : "#8b96a8",
        light ? "#f3f5f9" : "#252b37",
        light ? "#171c26" : "#edf0f5",
        light ? "#cdd5e2" : "#2b3342", accent,
        light ? "#cdd5e2" : "#2b3342", accent, accent,
        light ? "#f3f5f9" : "#171a21");
    gtk_css_provider_load_from_string(css, style);
    gtk_style_context_add_provider_for_display(gdk_display_get_default(),
        GTK_STYLE_PROVIDER(css), GTK_STYLE_PROVIDER_PRIORITY_USER);
    g_object_unref(css);
    g_free(style);

    state->win = gtk_application_window_new(app);
    gtk_widget_add_css_class(state->win, "audio-popup");
    gtk_window_set_decorated(GTK_WINDOW(state->win), FALSE);
    if (gtk_layer_is_supported()) {
        gtk_layer_init_for_window(GTK_WINDOW(state->win));
        gtk_layer_set_layer(GTK_WINDOW(state->win), GTK_LAYER_SHELL_LAYER_OVERLAY);
        gtk_layer_set_anchor(GTK_WINDOW(state->win), GTK_LAYER_SHELL_EDGE_TOP, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(state->win), GTK_LAYER_SHELL_EDGE_BOTTOM, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(state->win), GTK_LAYER_SHELL_EDGE_LEFT, TRUE);
        gtk_layer_set_anchor(GTK_WINDOW(state->win), GTK_LAYER_SHELL_EDGE_RIGHT, TRUE);
        gtk_layer_set_keyboard_mode(GTK_WINDOW(state->win),
            GTK_LAYER_SHELL_KEYBOARD_MODE_EXCLUSIVE);
    }

    GtkWidget *overlay = gtk_overlay_new();
    gtk_window_set_child(GTK_WINDOW(state->win), overlay);
    GtkWidget *backdrop = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_widget_set_hexpand(backdrop, TRUE);
    gtk_widget_set_vexpand(backdrop, TRUE);
    gtk_overlay_set_child(GTK_OVERLAY(overlay), backdrop);
    GtkGesture *outside = gtk_gesture_click_new();
    g_signal_connect(outside, "released", G_CALLBACK(on_backdrop_released), state);
    gtk_widget_add_controller(backdrop, GTK_EVENT_CONTROLLER(outside));

    state->card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    GtkWidget *card = state->card;
    gtk_widget_add_css_class(card, "audio-card");
    gtk_overlay_add_overlay(GTK_OVERLAY(overlay), card);
    position_window(state);
    GtkWidget *header = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_box_append(GTK_BOX(card), header);
    GtkWidget *title = gtk_label_new("Звук");
    gtk_widget_add_css_class(title, "audio-heading");
    gtk_widget_set_hexpand(title, TRUE);
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    gtk_box_append(GTK_BOX(header), title);
    GtkWidget *refresh = gtk_button_new_with_label("Обновить");
    gtk_box_append(GTK_BOX(header), refresh);
    g_signal_connect(refresh, "clicked", G_CALLBACK(on_refresh_clicked), state);
    state->output = make_group(state, card, FALSE);
    state->input = make_group(state, card, TRUE);

    state->bright_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_add_css_class(state->bright_box, "audio-section");
    GtkWidget *b_title = gtk_label_new("Яркость экрана");
    gtk_widget_add_css_class(b_title, "audio-title");
    gtk_label_set_xalign(GTK_LABEL(b_title), 0.0f);
    GtkWidget *b_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
    state->bright_scale = gtk_scale_new_with_range(GTK_ORIENTATION_HORIZONTAL, 1, 100, 1);
    gtk_widget_add_css_class(state->bright_scale, "audio-volume");
    gtk_widget_set_hexpand(state->bright_scale, TRUE);
    gtk_scale_set_draw_value(GTK_SCALE(state->bright_scale), FALSE);
    g_signal_connect(state->bright_scale, "value-changed",
        G_CALLBACK(on_brightness_changed), state);
    state->bright_value = gtk_label_new("100%");
    gtk_widget_add_css_class(state->bright_value, "audio-value");
    gtk_label_set_xalign(GTK_LABEL(state->bright_value), 1.0f);
    gtk_box_append(GTK_BOX(b_row), state->bright_scale);
    gtk_box_append(GTK_BOX(b_row), state->bright_value);
    gtk_box_append(GTK_BOX(state->bright_box), b_title);
    gtk_box_append(GTK_BOX(state->bright_box), b_row);
    gtk_box_append(GTK_BOX(card), state->bright_box);
    state->status = gtk_label_new(NULL);
    gtk_widget_add_css_class(state->status, "audio-status");
    gtk_label_set_xalign(GTK_LABEL(state->status), 0.0f);
    gtk_widget_set_visible(state->status, FALSE);
    gtk_box_append(GTK_BOX(card), state->status);

    GtkEventController *keys = gtk_event_controller_key_new();
    g_signal_connect(keys, "key-pressed", G_CALLBACK(on_key_pressed), state);
    gtk_widget_add_controller(state->win, keys);
    g_signal_connect(state->win, "close-request",
        G_CALLBACK(on_close_request), state);
    refresh_audio(state);
    gtk_window_present(GTK_WINDOW(state->win));
}

int main(int argc, char **argv) {
    State state = {0};
    GtkApplication *app = gtk_application_new("org.plume.Audio",
        G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &state);
    int result = g_application_run(G_APPLICATION(app), argc, argv);
    if (state.output) {
        if (state.output->volume_timer) g_source_remove(state.output->volume_timer);
        if (state.output->items) g_ptr_array_unref(state.output->items);
        g_free(state.output->current_name);
        g_free(state.output);
    }
    if (state.input) {
        if (state.input->volume_timer) g_source_remove(state.input->volume_timer);
        if (state.input->items) g_ptr_array_unref(state.input->items);
        g_free(state.input->current_name);
        g_free(state.input);
    }
    g_object_unref(app);
    return result;
}
