#define _GNU_SOURCE
#include <gtk/gtk.h>
#include "plume-popup.h"
#include <stdlib.h>
#include <string.h>

typedef struct {
    GtkWidget *btn;
    const char *label;
    const char *icon;
    const char *confirm;
    const char *const *cmd;
} PowerAction;

typedef struct {
    guint confirm_timer;
    GtkWidget *win;
    GtkWidget *card;
    PowerAction actions[5];
    int armed_idx;
    gboolean daemon_mode;
    gboolean pending;
} State;

static const char *const CMD_LOCK[]     = { "plume-lock", NULL };
static const char *const CMD_SUSPEND[]  = { "systemctl", "suspend", NULL };
static const char *const CMD_EXIT[]     = { "plume-services", "logout", NULL };
static const char *const CMD_REBOOT[]   = { "systemctl", "reboot", NULL };
static const char *const CMD_POWEROFF[] = { "systemctl", "poweroff", NULL };

static void set_action_title(PowerAction *action, const char *title) {
    GtkWidget *box = gtk_button_get_child(GTK_BUTTON(action->btn));
    gtk_label_set_text(GTK_LABEL(gtk_widget_get_last_child(box)), title);
}

static void reset_armed(State *st) {
    if (st->confirm_timer) {
        g_source_remove(st->confirm_timer);
        st->confirm_timer = 0;
    }
    for (int i = 0; i < 5; i++) {
        set_action_title(&st->actions[i], st->actions[i].label);
        gtk_widget_remove_css_class(st->actions[i].btn, "armed");
    }
    st->armed_idx = -1;
}

static gboolean disarm(gpointer data) {
    State *st = data;
    st->confirm_timer = 0;
    reset_armed(st);
    return G_SOURCE_REMOVE;
}

static void show_power(State *st) {
    plume_popup_place(st->card, PLUME_STATUS);
    reset_armed(st);
    gtk_widget_set_visible(st->win, TRUE);
}

static void action_failed(const PowerAction *action, const GError *error) {
    g_autofree char *message = g_strdup_printf("Не удалось выполнить действие «%s»", action->label);
    g_printerr("plume-power: %s: %s\n", message, error->message);
    plume_start("notify-send", message);
}

static void action_done(GObject *source, GAsyncResult *result, gpointer data) {
    State *st = data;
    g_autoptr(GError) error = NULL;
    if (!g_subprocess_wait_check_finish(G_SUBPROCESS(source), result, &error))
        action_failed(g_object_get_data(source, "action"), error);
    st->pending = FALSE;
    g_application_release(g_application_get_default());
}

static void on_btn_clicked(GtkButton *btn, gpointer user_data) {
    State *st = user_data;
    if (st->pending) return;
    int idx = GPOINTER_TO_INT(g_object_get_data(G_OBJECT(btn), "action-idx"));
    PowerAction *act = &st->actions[idx];

    if (act->confirm && st->armed_idx != idx) {
        reset_armed(st);
        st->armed_idx = idx;
        set_action_title(act, act->confirm);
        st->confirm_timer = g_timeout_add_seconds(6, disarm, st);
        gtk_widget_add_css_class(GTK_WIDGET(btn), "armed");
        return;
    }

    reset_armed(st);
    g_autoptr(GError) error = NULL;
    g_autoptr(GSubprocess) process = g_subprocess_newv(act->cmd, G_SUBPROCESS_FLAGS_NONE, &error);
    if (!process) {
        action_failed(act, error);
        return;
    }
    st->pending = TRUE;
    g_application_hold(g_application_get_default());
    g_object_set_data(G_OBJECT(process), "action", act);
    g_subprocess_wait_check_async(process, NULL, action_done, st);
    gtk_window_close(GTK_WINDOW(st->win));
}

static gboolean on_key_pressed(GtkEventControllerKey *ctrl, guint keyval, guint keycode,
                               GdkModifierType mods, gpointer user_data) {
    (void)ctrl; (void)keycode; (void)mods;
    State *st = user_data;
    if (keyval != GDK_KEY_Escape || st->armed_idx < 0) return FALSE;
    reset_armed(st);
    return TRUE;
}

static void on_activate(GtkApplication *app, gpointer user_data) {
    State *st = user_data;
    if (st->pending) return;
    if (st->win) {
        if (gtk_widget_get_visible(st->win))
            gtk_window_close(GTK_WINDOW(st->win));
        else
            show_power(st);
        return;
    }
    st->armed_idx = -1;

    if (st->daemon_mode) {
        g_application_hold(G_APPLICATION(app));
    }

    plume_style_install(app);
    st->win = gtk_application_window_new(app);
    g_object_add_weak_pointer(G_OBJECT(st->win), (gpointer *)&st->win);
    st->card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_widget_add_css_class(st->card, "power-menu");
    plume_popup_init(st->win, st->card, "plume-power");
    gtk_window_set_hide_on_close(GTK_WINDOW(st->win), st->daemon_mode);
    GtkWidget *title = plume_label(g_strcmp0(g_getenv("PLUME_NESTED"), "1") == 0
        ? "Вложенный сеанс" : "Сеанс", "section-label");
    gtk_widget_set_margin_bottom(title, 6);
    gtk_box_append(GTK_BOX(st->card), title);

    st->actions[0] = (PowerAction){ NULL, "Заблокировать", "system-lock-screen-symbolic", NULL, CMD_LOCK };
    st->actions[1] = (PowerAction){ NULL, "Сон", "weather-clear-night-symbolic", NULL, CMD_SUSPEND };
    st->actions[2] = (PowerAction){ NULL, "Выйти из Plume", "system-log-out-symbolic", "Выйти из сеанса?", CMD_EXIT };
    st->actions[3] = (PowerAction){ NULL, "Перезагрузить", "system-reboot-symbolic", "Перезагрузить сейчас?", CMD_REBOOT };
    st->actions[4] = (PowerAction){ NULL, "Выключить", "system-shutdown-symbolic", "Выключить сейчас?", CMD_POWEROFF };

    for (int i = 0; i < 5; i++) {
        GtkWidget *btn = plume_action(st->actions[i].icon, st->actions[i].label, NULL);
        if (i == 4) gtk_widget_add_css_class(btn, "destructive");
        g_object_set_data(G_OBJECT(btn), "action-idx", GINT_TO_POINTER(i));
        g_signal_connect(btn, "clicked", G_CALLBACK(on_btn_clicked), st);
        gtk_box_append(GTK_BOX(st->card), btn);
        st->actions[i].btn = btn;
        if ((i == 1 || i >= 3) && g_strcmp0(g_getenv("PLUME_NESTED"), "1") == 0)
            gtk_widget_set_visible(btn, FALSE);
    }

    GtkEventController *key_ctrl = gtk_event_controller_key_new();
    gtk_event_controller_set_propagation_phase(key_ctrl, GTK_PHASE_CAPTURE);
    g_signal_connect(key_ctrl, "key-pressed", G_CALLBACK(on_key_pressed), st);
    gtk_widget_add_controller(st->win, key_ctrl);

    if (!st->daemon_mode) {
        show_power(st);
    }
}

int main(int argc, char **argv) {
    gboolean daemon_mode = (argc > 1 && strcmp(argv[1], "--daemon") == 0);
    State st = { .daemon_mode = daemon_mode };
    GtkApplication *app = gtk_application_new("org.plume.Power", G_APPLICATION_DEFAULT_FLAGS);
    g_signal_connect(app, "activate", G_CALLBACK(on_activate), &st);
    int status = g_application_run(G_APPLICATION(app), 1, argv);
    if (st.confirm_timer) g_source_remove(st.confirm_timer);
    g_object_unref(app);
    return status;
}
