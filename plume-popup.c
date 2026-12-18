#include "plume-popup.h"
#include <gtk4-layer-shell.h>

static void dismiss(GtkGestureClick *gesture, int presses, double x, double y, gpointer window) {
    (void)gesture; (void)presses; (void)x; (void)y;
    gtk_window_close(GTK_WINDOW(window));
}

static gboolean escape(GtkEventControllerKey *controller, guint keyval,
    guint keycode, GdkModifierType modifiers, gpointer window) {
    (void)controller; (void)keycode; (void)modifiers;
    if (keyval != GDK_KEY_Escape) return FALSE;
    gtk_window_close(GTK_WINDOW(window));
    return TRUE;
}

static gboolean has_open_popover(GtkWidget *widget) {
    if (!gtk_widget_get_mapped(widget)) return FALSE;
    if (GTK_IS_POPOVER(widget)) return TRUE;
    for (GtkWidget *child = gtk_widget_get_first_child(widget); child;
            child = gtk_widget_get_next_sibling(child))
        if (has_open_popover(child)) return TRUE;
    return FALSE;
}

static gboolean check_focus(gpointer data) {
    GtkWidget *window = data;
    if (gtk_widget_get_mapped(window) && !gtk_window_is_active(GTK_WINDOW(window)) &&
        !has_open_popover(window))
        gtk_window_close(GTK_WINDOW(window));
    return G_SOURCE_REMOVE;
}

static void focus_changed(GtkWindow *window, GParamSpec *spec, gpointer data) {
    (void)spec; (void)data;
    /* A drop-down takes keyboard focus while its Wayland popup is being
     * mapped. Only dismiss the layer after GTK has finished that transition. */
    if (!gtk_window_is_active(window) && gtk_widget_get_mapped(GTK_WIDGET(window)))
        g_idle_add_full(G_PRIORITY_DEFAULT_IDLE, check_focus, g_object_ref(window), g_object_unref);
}

void plume_popup_init(GtkWidget *window, GtkWidget *card, const char *name) {
    GtkWindow *win = GTK_WINDOW(window);
    gtk_window_set_decorated(win, FALSE);
    gtk_widget_add_css_class(window, "plume-overlay");
    gtk_widget_add_css_class(card, "plume-surface");
    if (gtk_layer_is_supported()) {
        gtk_layer_init_for_window(win);
        gtk_layer_set_namespace(win, name);
        gtk_layer_set_layer(win, GTK_LAYER_SHELL_LAYER_OVERLAY);
        for (int i = 0; i < 4; i++)
            gtk_layer_set_anchor(win, (GtkLayerShellEdge)i, TRUE);
        gtk_layer_set_keyboard_mode(win, GTK_LAYER_SHELL_KEYBOARD_MODE_EXCLUSIVE);
        g_signal_connect(win, "notify::is-active", G_CALLBACK(focus_changed), NULL);
        /* A hidden layer can't reuse the Wayland frame clock from its
         * previous mapping. Keep the contents, but release the surface. */
        g_signal_connect_after(win, "hide", G_CALLBACK(gtk_widget_unrealize), NULL);
    }

    GtkWidget *overlay = gtk_overlay_new();
    GtkWidget *backdrop = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_window_set_child(win, overlay);
    gtk_overlay_set_child(GTK_OVERLAY(overlay), backdrop);
    /* Keep short menus at their natural size. Even at a high output scale
     * both ends of a tall menu should remain reachable. */
    GtkWidget *frame = gtk_scrolled_window_new();
    gtk_widget_set_focusable(frame, FALSE);
    gtk_scrolled_window_set_propagate_natural_height(GTK_SCROLLED_WINDOW(frame), TRUE);
    gtk_scrolled_window_set_propagate_natural_width(GTK_SCROLLED_WINDOW(frame), TRUE);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(frame), card);
    gtk_overlay_add_overlay(GTK_OVERLAY(overlay), frame);
    if (!gtk_layer_is_supported()) gtk_overlay_set_measure_overlay(GTK_OVERLAY(overlay), frame, TRUE);

    GtkGesture *click = gtk_gesture_click_new();
    gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(click), 0);
    g_signal_connect(click, "released", G_CALLBACK(dismiss), window);
    gtk_widget_add_controller(backdrop, GTK_EVENT_CONTROLLER(click));
    GtkEventController *keys = gtk_event_controller_key_new();
    g_signal_connect(keys, "key-pressed", G_CALLBACK(escape), window);
    gtk_widget_add_controller(window, keys);
}

void plume_popup_place(GtkWidget *card, PlumeAnchor anchor) {
    PlumeEdge edge = plume_panel_edge();
    gboolean side = edge == PLUME_LEFT || edge == PLUME_RIGHT;
    GtkAlign x = GTK_ALIGN_CENTER, y = GTK_ALIGN_CENTER;
    if (anchor != PLUME_CENTER) {
        if (side || anchor != PLUME_CLOCK) {
            gboolean right = side ? edge == PLUME_RIGHT : anchor == PLUME_STATUS;
            x = right ? GTK_ALIGN_END : GTK_ALIGN_START;
        }
        if (!side || anchor != PLUME_CLOCK) {
            gboolean bottom = side ? anchor == PLUME_STATUS : edge == PLUME_BOTTOM;
            y = bottom ? GTK_ALIGN_END : GTK_ALIGN_START;
        }
    }
    GtkWidget *frame = gtk_widget_get_ancestor(card, GTK_TYPE_SCROLLED_WINDOW);
    gtk_widget_set_halign(frame, x);
    gtk_widget_set_valign(frame, y);
    gtk_widget_set_margin_top(card, 12);
    gtk_widget_set_margin_bottom(card, 12);
    gtk_widget_set_margin_start(card, 12);
    gtk_widget_set_margin_end(card, 12);
}
