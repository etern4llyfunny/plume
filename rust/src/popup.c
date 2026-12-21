#include "plume-popup.h"

/* Keep the PlumeAnchor values on the C side of the interface. */
void plume_center_popup(GtkWidget *window, GtkWidget *card, const char *name) {
    plume_popup_init(window, card, name);
    plume_popup_place(card, PLUME_CENTER);
}

void plume_clock_popup(GtkWidget *window, GtkWidget *card, const char *name) {
    plume_popup_init(window, card, name);
    plume_popup_place(card, PLUME_CLOCK);
}

static void place_status(GtkWidget *window, GtkWidget *card) {
    (void)window;
    plume_popup_place(card, PLUME_STATUS);
}

void plume_status_popup(GtkWidget *window, GtkWidget *card, const char *name) {
    plume_popup_init(window, card, name);
    /* The panel may move while the daemon keeps the menu hidden. */
    g_signal_connect_object(window, "show", G_CALLBACK(place_status), card, 0);
}

static void place_apps(GtkWidget *window, GtkWidget *card) {
    (void)window;
    plume_popup_place(card, PLUME_APPS);
}

void plume_apps_popup(GtkWidget *window, GtkWidget *card, const char *name) {
    plume_popup_init(window, card, name);
    g_signal_connect_object(window, "show", G_CALLBACK(place_apps), card, 0);
}
