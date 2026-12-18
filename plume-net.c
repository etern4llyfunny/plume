#include <gtk/gtk.h>
#include "plume-popup.h"
#include "plume-network.h"

typedef struct {
    GtkWidget *win;
    GtkWidget *card;
} NetState;

static void on_open_settings(GtkButton *btn, gpointer data) {
    NetState *st = data;
    plume_start("plume-settings", g_object_get_data(G_OBJECT(btn), "page"));
    gtk_window_close(GTK_WINDOW(st->win));
}

static void on_activate(GtkApplication *app, gpointer data) {
    NetState *st = data;
    if (st->win) {
        gtk_window_close(GTK_WINDOW(st->win));
        return;
    }

    plume_style_install(app);
    st->win = gtk_application_window_new(app);
    g_object_add_weak_pointer(G_OBJECT(st->win), (gpointer *)&st->win);
    st->card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(st->card, "net-card");
    plume_popup_init(st->win, st->card, "plume-net");
    plume_popup_place(st->card, PLUME_STATUS);

    GtkWidget *header = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    GtkWidget *title = gtk_label_new("Сеть и Bluetooth");
    gtk_widget_add_css_class(title, "net-heading");
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    gtk_widget_set_hexpand(title, TRUE);
    gtk_box_append(GTK_BOX(header), title);
    gtk_box_append(GTK_BOX(st->card), header);

    GtkWidget *scroll = gtk_scrolled_window_new();
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(scroll),
        GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_propagate_natural_height(GTK_SCROLLED_WINDOW(scroll), TRUE);
    gtk_scrolled_window_set_max_content_height(GTK_SCROLLED_WINDOW(scroll), 492);
    GtkWidget *devices = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_box_append(GTK_BOX(devices), plume_network_new(TRUE, TRUE));
    gtk_box_append(GTK_BOX(devices), plume_bluetooth_new(TRUE));
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(scroll), devices);
    gtk_box_append(GTK_BOX(st->card), scroll);

    GtkWidget *footer = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    const char *labels[] = { "Wi-Fi", "Сеть", "Bluetooth" };
    const char *pages[] = { "--page=wifi", "--page=network", "--page=bluetooth" };
    for (guint i = 0; i < G_N_ELEMENTS(labels); i++) {
        GtkWidget *button = gtk_button_new_with_label(labels[i]);
        gtk_widget_set_hexpand(button, TRUE);
        g_object_set_data(G_OBJECT(button), "page", (gpointer)pages[i]);
        g_signal_connect(button, "clicked", G_CALLBACK(on_open_settings), st);
        gtk_box_append(GTK_BOX(footer), button);
    }
    gtk_box_append(GTK_BOX(st->card), footer);


    gtk_widget_set_visible(st->win, TRUE);
}

int main(int argc, char **argv) {
    NetState st = {0};
    GtkApplication *app = gtk_application_new("org.plume.Net", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int res = g_application_run(G_APPLICATION(app), argc, argv);
    g_object_unref(app);
    return res;
}
