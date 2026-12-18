#include "plume-mixer.h"
#include <math.h>

typedef struct {
    GtkWidget *box, *scale, *value, *error;
    guint pending;
    gboolean syncing, saving, changed;
} Brightness;

int plume_brightness_percent(const char *output) {
    if (!output || !*output) return -1;
    g_auto(GStrv) fields = g_strsplit(output, ",", 5);
    if (g_strv_length(fields) != 5 || !g_str_equal(fields[1], "backlight") ||
            !g_ascii_isdigit(fields[3][0])) return -1;
    char *end;
    guint64 percent = g_ascii_strtoull(fields[3], &end, 10);
    return g_str_equal(end, "%") && percent <= 100 ? (int)percent : -1;
}

static void show(Brightness *light, int percent) {
    char text[16];
    g_snprintf(text, sizeof(text), "%d%%", percent);
    gtk_label_set_text(GTK_LABEL(light->value), text);
}

static void read_level(const char *output, gpointer data) {
    Brightness *light = data;
    int percent = plume_brightness_percent(output);
    if (percent < 0) return;
    light->syncing = TRUE;
    gtk_range_set_value(GTK_RANGE(light->scale), percent);
    show(light, percent);
    gtk_widget_set_visible(light->box, TRUE);
    light->syncing = FALSE;
}

static gboolean apply(gpointer data);

static void saved(const char *output, gpointer data) {
    Brightness *light = data;
    light->saving = FALSE;
    if (light->changed) {
        apply(light);
        return;
    }
    gtk_widget_set_visible(light->error, plume_brightness_percent(output) < 0);
    read_level(output, light);
}

static gboolean apply(gpointer data) {
    Brightness *light = data;
    light->pending = 0;
    light->saving = TRUE;
    light->changed = FALSE;
    int percent = (int)round(gtk_range_get_value(GTK_RANGE(light->scale)));
    g_autofree char *value = g_strdup_printf("%d%%", percent);
    const char *argv[] = { "brightnessctl", "-c", "backlight", "-m", "set", value, NULL };
    plume_query(light->scale, argv, saved, light);
    return G_SOURCE_REMOVE;
}

static void changed(GtkRange *scale, gpointer data) {
    Brightness *light = data;
    if (light->syncing) return;
    show(light, (int)round(gtk_range_get_value(scale)));
    light->changed = TRUE;
    if (!light->pending && !light->saving)
        light->pending = g_timeout_add(65, apply, light);
}

static void unmap(GtkWidget *widget, gpointer data) {
    (void)widget;
    Brightness *light = data;
    g_clear_handle_id(&light->pending, g_source_remove);
    if (light->changed) apply(light);
}

static void free_brightness(gpointer data) {
    Brightness *light = data;
    g_clear_handle_id(&light->pending, g_source_remove);
    g_free(light);
}

GtkWidget *plume_brightness_new(gboolean compact) {
    Brightness *light = g_new0(Brightness, 1);
    light->box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 6);
    g_object_set_data_full(G_OBJECT(light->box), "brightness", light, free_brightness);
    gtk_widget_set_visible(light->box, FALSE);
    if (!compact) {
        gtk_widget_add_css_class(light->box, "audio-section");
        gtk_box_append(GTK_BOX(light->box), plume_label("Яркость экрана", "plume-title"));
    }
    GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    GtkWidget *image = gtk_image_new_from_icon_name("display-brightness-symbolic");
    gtk_widget_set_size_request(image, 34, -1);
    gtk_box_append(GTK_BOX(row), image);
    light->scale = gtk_scale_new_with_range(GTK_ORIENTATION_HORIZONTAL, 1, 100, 1);
    gtk_widget_set_hexpand(light->scale, TRUE);
    gtk_range_set_round_digits(GTK_RANGE(light->scale), 0);
    gtk_accessible_update_property(GTK_ACCESSIBLE(light->scale),
        GTK_ACCESSIBLE_PROPERTY_LABEL, "Яркость экрана", -1);
    gtk_box_append(GTK_BOX(row), light->scale);
    light->value = plume_label(NULL, "audio-value");
    gtk_label_set_xalign(GTK_LABEL(light->value), 1.0f);
    gtk_box_append(GTK_BOX(row), light->value);
    gtk_box_append(GTK_BOX(light->box), row);
    light->error = plume_label("Не удалось изменить яркость", "error");
    gtk_widget_set_visible(light->error, FALSE);
    gtk_box_append(GTK_BOX(light->box), light->error);
    g_signal_connect(light->scale, "value-changed", G_CALLBACK(changed), light);
    g_signal_connect(light->box, "unmap", G_CALLBACK(unmap), light);
    const char *query[] = { "brightnessctl", "-c", "backlight", "-m", NULL };
    plume_query(light->scale, query, read_level, light);
    return light->box;
}
