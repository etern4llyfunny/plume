#include <gtk/gtk.h>
#include "plume-popup.h"
#include "plume-mixer.h"

typedef struct {
    GtkWidget *win;
    GtkWidget *card;
} State;

static void open_settings(GtkButton *button, gpointer data) {
    (void)button;
    State *state = data;
    if (plume_start("plume-settings", "--page=sound")) gtk_window_close(GTK_WINDOW(state->win));
}

static void on_activate(GtkApplication *app, gpointer user_data) {
    State *state = user_data;
    if (state->win) {
        gtk_window_close(GTK_WINDOW(state->win));
        return;
    }
    plume_style_install(app);
    state->win = gtk_application_window_new(app);
    g_object_add_weak_pointer(G_OBJECT(state->win), (gpointer *)&state->win);
    state->card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 12);
    gtk_widget_add_css_class(state->card, "audio-card");
    plume_popup_init(state->win, state->card, "plume-audio");
    plume_popup_place(state->card, PLUME_STATUS);
    GtkWidget *card = state->card;

    GtkWidget *header = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_box_append(GTK_BOX(card), header);
    GtkWidget *title = gtk_label_new("Звук");
    gtk_widget_add_css_class(title, "audio-heading");
    gtk_widget_set_hexpand(title, TRUE);
    gtk_label_set_xalign(GTK_LABEL(title), 0.0f);
    gtk_box_append(GTK_BOX(header), title);
    GtkWidget *settings = plume_icon_button("preferences-system-symbolic", "Настройки звука");
    gtk_box_append(GTK_BOX(header), settings);
    g_signal_connect(settings, "clicked", G_CALLBACK(open_settings), state);
    gtk_box_append(GTK_BOX(card), plume_mixer_new(PLUME_MIXER_POPUP));
    gtk_box_append(GTK_BOX(card), plume_brightness_new(FALSE));

    gtk_widget_set_visible(state->win, TRUE);
}

int main(int argc, char **argv) {
    State state = {0};
    GtkApplication *app = gtk_application_new("org.plume.Audio",
        G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &state);
    int result = g_application_run(G_APPLICATION(app), argc, argv);
    g_object_unref(app);
    return result;
}
