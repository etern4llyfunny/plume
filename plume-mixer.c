#include "plume-mixer.h"
#include "plume-sound.h"
#include <math.h>

typedef struct Mixer Mixer;

typedef struct {
    Mixer *mixer;
    GtkWidget *box, *choice, *mute, *scale, *value, *empty, *boost;
    gboolean input;
} Channel;

struct Mixer {
    GtkWidget *root, *status, *retry;
    PlumeMixerView view;
    PlumeSound *sound;
    Channel input, output;
    gboolean syncing;
};

static void status(Mixer *mixer, const char *message, gboolean retry) {
    gtk_label_set_text(GTK_LABEL(mixer->status), message ? message : "");
    gtk_widget_set_visible(mixer->status, message != NULL);
    gtk_widget_set_visible(mixer->retry, retry);
    gtk_widget_set_visible(gtk_widget_get_parent(mixer->status), message != NULL || retry);
}

static void error(Mixer *mixer) {
    status(mixer, "Не удалось изменить звук", TRUE);
    plume_sound_connect(mixer->sound);
}

static void show_percent(GtkWidget *label, int value) {
    char text[16];
    g_snprintf(text, sizeof(text), "%d%%", value);
    gtk_label_set_text(GTK_LABEL(label), text);
}

static void volume_changed(GtkRange *scale, gpointer data) {
    Channel *channel = data;
    Mixer *mixer = channel->mixer;
    if (mixer->syncing) return;
    int value = (int)round(gtk_range_get_value(scale));
    show_percent(channel->value, value);
    const PlumeDevice *device = plume_sound_default(mixer->sound, channel->input);
    if (!plume_sound_volume(mixer->sound, device, value)) error(mixer);
}

static void boost_toggled(GtkCheckButton *button, gpointer data) {
    Channel *channel = data;
    int limit = gtk_check_button_get_active(button) ? 150 : 100;
    gtk_range_set_range(GTK_RANGE(channel->scale), 0, limit);
}

static void toggle_mute(GtkButton *button, gpointer data) {
    Channel *channel = data;
    Mixer *mixer = channel->mixer;
    const PlumeDevice *device = plume_sound_default(mixer->sound, channel->input);
    if (!device) return;
    gtk_widget_set_sensitive(GTK_WIDGET(button), FALSE);
    if (!plume_sound_mute(mixer->sound, device, !device->muted)) error(mixer);
}

static void device_selected(GObject *choice, GParamSpec *spec, gpointer data) {
    (void)spec;
    Channel *channel = data;
    Mixer *mixer = channel->mixer;
    if (mixer->syncing) return;
    guint index = gtk_drop_down_get_selected(GTK_DROP_DOWN(choice));
    const GPtrArray *devices = plume_sound_devices(mixer->sound, channel->input);
    if (!devices || index >= devices->len) return;
    const PlumeDevice *device = devices->pdata[index];
    if (device == plume_sound_default(mixer->sound, channel->input)) return;
    gtk_widget_set_sensitive(channel->box, FALSE);
    if (!plume_sound_select(mixer->sound, device)) error(mixer);
}

static void refresh_choices(Channel *channel, const PlumeDevice *device) {
    GtkDropDown *choice = GTK_DROP_DOWN(channel->choice);
    const GPtrArray *devices = plume_sound_devices(channel->mixer->sound, channel->input);
    GtkStringList *model = GTK_STRING_LIST(gtk_drop_down_get_model(choice));
    guint count = g_list_model_get_n_items(G_LIST_MODEL(model));
    guint selected = 0;
    gboolean rebuild = count != devices->len;
    for (guint i = 0; i < devices->len; i++) {
        const PlumeDevice *item = devices->pdata[i];
        if (item == device) selected = i;
        if (!rebuild && g_strcmp0(gtk_string_list_get_string(model, i), item->description))
            rebuild = TRUE;
    }
    if (rebuild) {
        g_autofree const char **names = g_new0(const char *, devices->len + 1);
        for (guint i = 0; i < devices->len; i++) {
            const PlumeDevice *item = devices->pdata[i];
            names[i] = item->description;
        }
        gtk_string_list_splice(model, 0, count, names);
    }
    gtk_drop_down_set_selected(choice, selected);
    gtk_widget_set_tooltip_text(channel->choice, device->description);
    gtk_widget_set_sensitive(channel->choice, devices->len > 1);
    gtk_drop_down_set_show_arrow(choice, devices->len > 1);
}

static void refresh_channel(Channel *channel) {
    Mixer *mixer = channel->mixer;
    const PlumeDevice *device = plume_sound_default(mixer->sound, channel->input);
    gtk_widget_set_visible(channel->box, device != NULL);
    gtk_widget_set_visible(channel->empty, device == NULL);
    gtk_widget_set_sensitive(channel->box, TRUE);
    if (!device) return;
    if (channel->choice) refresh_choices(channel, device);
    gtk_widget_set_sensitive(channel->mute, TRUE);
    const char *icon = plume_sound_icon(channel->input, device->muted, device->percent);
    gtk_button_set_icon_name(GTK_BUTTON(channel->mute), icon);
    const char *action = channel->input ?
        (device->muted ? "Включить микрофон" : "Выключить микрофон") :
        (device->muted ? "Включить звук" : "Выключить звук");
    gtk_widget_set_tooltip_text(channel->mute, action);
    gtk_accessible_update_property(GTK_ACCESSIBLE(channel->mute), GTK_ACCESSIBLE_PROPERTY_LABEL, action, -1);
    if (device->muted) gtk_widget_add_css_class(channel->mute, "muted");
    else gtk_widget_remove_css_class(channel->mute, "muted");
    if (channel->boost && device->percent > 100)
        gtk_check_button_set_active(GTK_CHECK_BUTTON(channel->boost), TRUE);
    int max = (channel->boost && gtk_check_button_get_active(GTK_CHECK_BUTTON(channel->boost)))
        ? 150 : CLAMP(device->percent, 100, 150);
    gtk_range_set_range(GTK_RANGE(channel->scale), 0, max);
    gtk_range_set_value(GTK_RANGE(channel->scale), device->percent);
    show_percent(channel->value, device->percent);
}

static void update(PlumeSound *sound, PlumeSoundStatus state, gpointer data) {
    (void)sound;
    Mixer *mixer = data;
    mixer->syncing = TRUE;
    gboolean offline = state == PLUME_SOUND_OFFLINE;
    status(mixer, offline ? "Служба звука недоступна" :
        state == PLUME_SOUND_FAILED ? "Ошибка управления звуком" : NULL, state != PLUME_SOUND_READY);
    refresh_channel(&mixer->output);
    if (offline) gtk_widget_set_visible(mixer->output.empty, FALSE);
    if (mixer->view != PLUME_MIXER_LEVEL) {
        refresh_channel(&mixer->input);
        if (offline) gtk_widget_set_visible(mixer->input.empty, FALSE);
    }
    mixer->syncing = FALSE;
}

static void setup_item(GtkSignalListItemFactory *factory, GtkListItem *item, gpointer data) {
    (void)factory;
    GtkWidget *label = plume_label(NULL, NULL);
    gtk_label_set_ellipsize(GTK_LABEL(label), PANGO_ELLIPSIZE_END);
    gtk_label_set_max_width_chars(GTK_LABEL(label), GPOINTER_TO_INT(data));
    gtk_list_item_set_child(item, label);
}

static void bind_item(GtkSignalListItemFactory *factory, GtkListItem *item, gpointer data) {
    (void)factory; (void)data;
    const char *name = gtk_string_object_get_string(GTK_STRING_OBJECT(gtk_list_item_get_item(item)));
    GtkWidget *label = gtk_list_item_get_child(item);
    gtk_label_set_text(GTK_LABEL(label), name);
    gtk_widget_set_tooltip_text(label, name);
}

static void add_channel(Mixer *mixer, Channel *channel, gboolean input) {
    gboolean simple = mixer->view == PLUME_MIXER_LEVEL;
    channel->mixer = mixer;
    channel->input = input;
    channel->box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_set_visible(channel->box, FALSE);
    gtk_box_append(GTK_BOX(mixer->root), channel->box);
    channel->empty = plume_label(input ? "Микрофон не найден" : "Устройство вывода не найдено",
        "plume-muted");
    gtk_widget_set_visible(channel->empty, FALSE);
    gtk_box_append(GTK_BOX(mixer->root), channel->empty);
    if (!simple) {
        gtk_widget_add_css_class(channel->box,
            mixer->view == PLUME_MIXER_SETTINGS ? "ps-card" : "audio-section");
        const char *label = input ? "Микрофон" : "Вывод звука";
        gtk_box_append(GTK_BOX(channel->box), plume_label(label, "plume-title"));
        channel->choice = gtk_drop_down_new(G_LIST_MODEL(gtk_string_list_new(NULL)), NULL);
        g_autoptr(GtkListItemFactory) factory = gtk_signal_list_item_factory_new();
        int width = mixer->view == PLUME_MIXER_SETTINGS ? 44 : 27;
        g_signal_connect(factory, "setup", G_CALLBACK(setup_item), GINT_TO_POINTER(width));
        g_signal_connect(factory, "bind", G_CALLBACK(bind_item), NULL);
        gtk_drop_down_set_factory(GTK_DROP_DOWN(channel->choice), factory);
        gtk_accessible_update_property(GTK_ACCESSIBLE(channel->choice),
            GTK_ACCESSIBLE_PROPERTY_LABEL, label, -1);
        gtk_box_append(GTK_BOX(channel->box), channel->choice);
        g_signal_connect(channel->choice, "notify::selected", G_CALLBACK(device_selected), channel);
    }

    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    gtk_box_append(GTK_BOX(channel->box), row);
    channel->mute = plume_icon_button("audio-volume-high-symbolic", "Звук");
    gtk_box_append(GTK_BOX(row), channel->mute);
    g_signal_connect(channel->mute, "clicked", G_CALLBACK(toggle_mute), channel);
    channel->scale = gtk_scale_new_with_range(GTK_ORIENTATION_HORIZONTAL, 0, 100, 1);
    gtk_widget_set_hexpand(channel->scale, TRUE);
    gtk_range_set_round_digits(GTK_RANGE(channel->scale), 0);
    gtk_accessible_update_property(GTK_ACCESSIBLE(channel->scale), GTK_ACCESSIBLE_PROPERTY_LABEL,
        input ? "Громкость микрофона" : "Громкость", -1);
    gtk_box_append(GTK_BOX(row), channel->scale);
    g_signal_connect(channel->scale, "value-changed", G_CALLBACK(volume_changed), channel);
    channel->value = plume_label(NULL, "audio-value");
    gtk_label_set_xalign(GTK_LABEL(channel->value), 1);
    gtk_box_append(GTK_BOX(row), channel->value);
    if (mixer->view == PLUME_MIXER_SETTINGS) {
        channel->boost = gtk_check_button_new_with_label("Разрешить усиление до 150%");
        g_signal_connect(channel->boost, "toggled", G_CALLBACK(boost_toggled), channel);
        gtk_box_append(GTK_BOX(channel->box), channel->boost);
    }
}

static void connect_sound(GtkWidget *widget, gpointer data) {
    (void)widget;
    Mixer *mixer = data;
    plume_sound_connect(mixer->sound);
}

static void free_mixer(gpointer data) {
    Mixer *mixer = data;
    plume_sound_free(mixer->sound);
    g_free(mixer);
}

GtkWidget *plume_mixer_new(PlumeMixerView view) {
    Mixer *mixer = g_new0(Mixer, 1);
    mixer->view = view;
    mixer->sound = plume_sound_new(update, mixer);
    mixer->root = gtk_box_new(GTK_ORIENTATION_VERTICAL, view == PLUME_MIXER_LEVEL ? 0 : 10);
    g_object_set_data_full(G_OBJECT(mixer->root), "mixer", mixer, free_mixer);
    add_channel(mixer, &mixer->output, FALSE);
    if (view != PLUME_MIXER_LEVEL) add_channel(mixer, &mixer->input, TRUE);

    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    mixer->status = plume_label("Подключение к службе звука…", "plume-muted");
    gtk_widget_set_hexpand(mixer->status, TRUE);
    gtk_box_append(GTK_BOX(row), mixer->status);
    mixer->retry = plume_icon_button("view-refresh-symbolic", "Повторить подключение");
    gtk_widget_set_visible(mixer->retry, FALSE);
    gtk_box_append(GTK_BOX(row), mixer->retry);
    gtk_box_append(GTK_BOX(mixer->root), row);
    g_signal_connect(mixer->retry, "clicked", G_CALLBACK(connect_sound), mixer);
    g_signal_connect(mixer->root, "map", G_CALLBACK(connect_sound), mixer);
    return mixer->root;
}
