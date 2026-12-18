#include <gtk/gtk.h>
#include "plume-popup.h"
#include <stdlib.h>
#include <string.h>

typedef struct {
    GtkWidget *win;
    GtkWidget *card;
    guint timer;
    const char *mode;
} ShotState;

static gboolean delayed_shot(gpointer data) {
    ShotState *st = data;
    st->timer = 0;
    plume_start("plume-screenshot", st->mode);
    gtk_window_destroy(GTK_WINDOW(st->win));
    return G_SOURCE_REMOVE;
}

static void on_shot_btn(GtkButton *b, gpointer data) {
    ShotState *st = data;
    if (st->timer) return;
    st->mode = g_object_get_data(G_OBJECT(b), "mode");
    guint delay = GPOINTER_TO_UINT(g_object_get_data(G_OBJECT(b), "delay"));
    gtk_widget_set_visible(st->win, FALSE);
    st->timer = g_timeout_add(delay ? delay * 1000 : 180, delayed_shot, st);
}

static void on_open_dir(GtkButton *b, gpointer data) {
    (void)b;
    ShotState *st = data;
    plume_start("plume-screenshot", "open");
    gtk_window_close(GTK_WINDOW(st->win));
}

static GtkWidget *make_btn(const char *label, const char *mode, int delay, ShotState *st) {
    const char *icon = delay ? "alarm-symbolic" :
        (g_str_equal(mode, "area") ? "edit-select-all-symbolic" : "video-display-symbolic");
    GtkWidget *b = plume_action(icon, label, NULL);
    gtk_widget_add_css_class(b, "shot-btn");
    g_object_set_data(G_OBJECT(b), "mode", (gpointer)mode);
    g_object_set_data(G_OBJECT(b), "delay", GINT_TO_POINTER(delay));
    g_signal_connect(b, "clicked", G_CALLBACK(on_shot_btn), st);
    return b;
}

static void on_activate(GtkApplication *app, gpointer data) {
    ShotState *st = data;
    if (st->win) {
        /* Reopening the picker cancels the pending capture. */
        g_clear_handle_id(&st->timer, g_source_remove);
        gtk_widget_set_visible(st->win, TRUE);
        return;
    }

    plume_style_install(app);
    st->win = gtk_application_window_new(app);
    st->card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(st->card, "shot-card");
    plume_popup_init(st->win, st->card, "plume-screenshot-ui");
    plume_popup_place(st->card, PLUME_CENTER);

    GtkWidget *title = gtk_label_new("Снимок экрана");
    gtk_widget_add_css_class(title, "shot-title");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    gtk_box_append(GTK_BOX(st->card), title);

    gtk_box_append(GTK_BOX(st->card), make_btn("Весь экран", "full", 0, st));
    gtk_box_append(GTK_BOX(st->card), make_btn("Выбрать область", "area", 0, st));
    gtk_box_append(GTK_BOX(st->card), make_btn("Весь экран через 3 секунды", "full", 3, st));
    gtk_box_append(GTK_BOX(st->card), make_btn("Весь экран через 5 секунд", "full", 5, st));

    GtkWidget *folder = plume_action("folder-open-symbolic", "Открыть папку снимков", NULL);
    gtk_widget_add_css_class(folder, "shot-btn");
    g_signal_connect(folder, "clicked", G_CALLBACK(on_open_dir), st);
    gtk_box_append(GTK_BOX(st->card), folder);

    gtk_widget_set_visible(st->win, TRUE);
}

int main(int argc, char **argv) {
    ShotState st = {0};
    GtkApplication *app = gtk_application_new("org.plume.ScreenshotUI", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    g_clear_handle_id(&st.timer, g_source_remove);
    g_object_unref(app);
    return res;
}
