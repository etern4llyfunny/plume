#include "plume-popup.h"
#include "plume-mixer.h"
#include <string.h>

typedef enum { WIFI, BLUETOOTH, QUIET, DARK, N_TILES } TileKind;

typedef struct {
    GtkWidget *button, *icon, *hint, *error;
    TileKind kind;
    gboolean active;
} Tile;

typedef struct {
    Tile tiles[N_TILES];
} Control;

static void tile_refresh(Tile *tile);

static void tile_status(const char *output, gpointer data) {
    Tile *tile = data;
    gboolean available = output != NULL;
    const char *hint = NULL;
    const char *icon = NULL;
    switch (tile->kind) {
    case WIFI:
        available = output && (g_str_equal(output, "enabled:enabled") ||
                               g_str_equal(output, "enabled:disabled"));
        tile->active = available && g_str_equal(output, "enabled:enabled");
        if (output && g_str_has_prefix(output, "disabled:")) hint = "Заблокирован";
        icon = tile->active ? "network-wireless-signal-good-symbolic" : "network-wireless-offline-symbolic";
        break;
    case BLUETOOTH:
        available = output && strstr(output, "Powered: ");
        tile->active = available && strstr(output, "Powered: yes");
        icon = tile->active ? "bluetooth-active-symbolic" : "bluetooth-disabled-symbolic";
        break;
    case QUIET:
        tile->active = available && strstr(output, "do-not-disturb");
        icon = tile->active ? "notifications-disabled-symbolic" : "preferences-system-notifications-symbolic";
        break;
    case DARK:
        tile->active = !plume_theme().light;
        icon = tile->active ? "weather-clear-night-symbolic" : "weather-clear-symbolic";
        break;
    default:
        return;
    }
    if (!hint) hint = !available ? "Недоступно" : tile->active ? "Включено" : "Выключено";
    gtk_image_set_from_icon_name(GTK_IMAGE(tile->icon), icon);
    gtk_label_set_text(GTK_LABEL(tile->hint), hint);
    gtk_widget_set_sensitive(tile->button, available);
    if (tile->active)
        gtk_widget_add_css_class(tile->button, "selected");
    else
        gtk_widget_remove_css_class(tile->button, "selected");
    gtk_accessible_update_state(GTK_ACCESSIBLE(tile->button), GTK_ACCESSIBLE_STATE_PRESSED,
        tile->active ? GTK_ACCESSIBLE_TRISTATE_TRUE : GTK_ACCESSIBLE_TRISTATE_FALSE, -1);
}

static void tile_refresh(Tile *tile) {
    static const char *const queries[][7] = {
        [WIFI] = { "nmcli", "-t", "-f", "WIFI-HW,WIFI", "general", NULL },
        [BLUETOOTH] = { "bluetoothctl", "show", NULL },
        [QUIET] = { "makoctl", "mode", NULL }
    };
    if (tile->kind == DARK) tile_status("", tile);
    else plume_query(tile->button, queries[tile->kind], tile_status, tile);
}

static void tile_done(const char *output, gpointer data) {
    Tile *tile = data;
    gtk_widget_set_visible(tile->error, output == NULL);
    tile_refresh(tile);
}

static void tile_toggle(GtkButton *button, gpointer data) {
    Tile *tile = data;
    const char *action = tile->active ? "off" : "on";
    const char *const commands[][5] = {
        [WIFI] = { "nmcli", "radio", "wifi", action, NULL },
        [BLUETOOTH] = { "bluetoothctl", "power", action, NULL },
        [QUIET] = { "makoctl", "mode", "-t", "do-not-disturb", NULL },
        [DARK] = { "plume-apply-theme", NULL }
    };
    if (tile->kind == DARK && !plume_set_pref("theme.ini", "mode",
            tile->active ? "light" : "dark", NULL)) {
        gtk_widget_set_visible(tile->error, TRUE);
        return;
    }
    gtk_widget_set_sensitive(GTK_WIDGET(button), FALSE);
    plume_query(tile->button, commands[tile->kind], tile_done, tile);
}

static GtkWidget *make_tile(Tile *tile, TileKind kind, GtkWidget *error) {
    static const char *names[] = { "Wi-Fi", "Bluetooth", "Не беспокоить", "Тёмная тема" };
    tile->kind = kind;
    tile->error = error;
    tile->button = gtk_button_new();
    gtk_widget_add_css_class(tile->button, "control-tile");
    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    tile->icon = gtk_image_new();
    gtk_image_set_pixel_size(GTK_IMAGE(tile->icon), 16);
    gtk_box_append(GTK_BOX(box), tile->icon);
    GtkWidget *text = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_box_append(GTK_BOX(text), plume_label(names[kind], "plume-title"));
    tile->hint = plume_label("Проверка…", "plume-muted");
    gtk_box_append(GTK_BOX(text), tile->hint);
    gtk_box_append(GTK_BOX(box), text);
    gtk_button_set_child(GTK_BUTTON(tile->button), box);
    gtk_widget_set_sensitive(tile->button, FALSE);
    g_signal_connect(tile->button, "clicked", G_CALLBACK(tile_toggle), tile);
    tile_refresh(tile);
    return tile->button;
}

static void open_tool(GtkButton *button, gpointer data) {
    const char *program = data;
    if (plume_start(program, NULL))
        gtk_window_close(GTK_WINDOW(gtk_widget_get_root(GTK_WIDGET(button))));
}

static void open_button(GtkWidget *box, const char *icon, const char *title, const char *program) {
    GtkWidget *button = plume_icon_button(icon, title);
    g_signal_connect(button, "clicked", G_CALLBACK(open_tool), (gpointer)program);
    gtk_box_append(GTK_BOX(box), button);
}

static void activate(GtkApplication *app, gpointer data) {
    (void)data;
    GtkWindow *previous = gtk_application_get_active_window(app);
    if (previous) {
        gtk_window_close(previous);
        return;
    }
    plume_style_install(app);
    GtkWidget *win = gtk_application_window_new(app);
    Control *control = g_new0(Control, 1);
    g_object_set_data_full(G_OBJECT(win), "control", control, g_free);
    GtkWidget *card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(card, "control");
    plume_popup_init(win, card, "plume-control");
    plume_popup_place(card, PLUME_STATUS);
    GtkWidget *heading = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *title = plume_label("Быстрые настройки", "plume-heading");
    gtk_widget_set_hexpand(title, TRUE);
    gtk_box_append(GTK_BOX(heading), title);
    open_button(heading, "preferences-system-symbolic", "Все настройки", "plume-settings");
    gtk_box_append(GTK_BOX(card), heading);
    GtkWidget *error = plume_label("Не удалось применить настройку", "error");
    gtk_widget_set_visible(error, FALSE);
    GtkWidget *grid = gtk_grid_new();
    gtk_grid_set_row_spacing(GTK_GRID(grid), 8);
    gtk_grid_set_column_spacing(GTK_GRID(grid), 8);
    gtk_grid_set_column_homogeneous(GTK_GRID(grid), TRUE);
    for (guint i = 0; i < N_TILES; i++) {
        GtkWidget *button = make_tile(&control->tiles[i], i, error);
        gtk_grid_attach(GTK_GRID(grid), button, i % 2, i / 2, 1, 1);
    }
    gtk_box_append(GTK_BOX(card), grid);
    GtkWidget *levels = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
    gtk_box_append(GTK_BOX(levels), plume_mixer_new(PLUME_MIXER_LEVEL));
    gtk_box_append(GTK_BOX(levels), plume_brightness_new(TRUE));
    gtk_box_append(GTK_BOX(card), levels);
    gtk_box_append(GTK_BOX(card), error);
    gtk_box_append(GTK_BOX(card), gtk_separator_new(GTK_ORIENTATION_HORIZONTAL));
    GtkWidget *links = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    open_button(links, "network-wired-symbolic", "Сеть и Bluetooth", "plume-net");
    open_button(links, "audio-speakers-symbolic", "Устройства звука", "plume-audio");
    open_button(links, "camera-photo-symbolic", "Снимок экрана", "plume-screenshot-ui");
    open_button(links, "power-profile-performance-symbolic", "Системный монитор", "plume-monitor");
    GtkWidget *space = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 0);
    gtk_widget_set_hexpand(space, TRUE);
    gtk_box_append(GTK_BOX(links), space);
    open_button(links, "system-shutdown-symbolic", "Завершение работы", "plume-power");
    gtk_box_append(GTK_BOX(card), links);

    gtk_widget_set_visible(win, TRUE);
}

int main(int argc, char **argv) {
    g_autoptr(GtkApplication) app = gtk_application_new("org.plume.Control", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(activate), NULL);
    return g_application_run(G_APPLICATION(app), argc, argv);
}
