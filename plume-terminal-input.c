#define PCRE2_CODE_UNIT_WIDTH 8
#include <pcre2.h>
#include <string.h>

#include "plume-terminal-input.h"

static gboolean can_paste(VteTerminal *terminal) {
    return gtk_widget_get_mapped(GTK_WIDGET(terminal)) && vte_terminal_get_input_enabled(terminal);
}

static void paste_answer(GObject *source, GAsyncResult *result, gpointer data) {
    g_autoptr(VteTerminal) terminal = data;
    int answer = gtk_alert_dialog_choose_finish(GTK_ALERT_DIALOG(source), result, NULL);
    g_object_set_data(G_OBJECT(terminal), "paste-pending", NULL);
    if (answer == 1 && can_paste(terminal))
        vte_terminal_paste_text(terminal, g_object_get_data(source, "paste-text"));
}

static void clipboard_ready(GObject *source, GAsyncResult *result, gpointer data) {
    g_autoptr(VteTerminal) terminal = data;
    g_autofree char *text = gdk_clipboard_read_text_finish(GDK_CLIPBOARD(source), result, NULL);
    if (!text || !*text || !can_paste(terminal)) {
        g_object_set_data(G_OBJECT(terminal), "paste-pending", NULL);
        return;
    }
    if (!strpbrk(text, "\r\n")) {
        g_object_set_data(G_OBJECT(terminal), "paste-pending", NULL);
        vte_terminal_paste_text(terminal, text);
        return;
    }
    /* Keep exactly the text that was reviewed, even if the clipboard changes. */
    g_autoptr(GtkAlertDialog) dialog = gtk_alert_dialog_new("Вставить текст с переносами строк?");
    const char *buttons[] = { "Отмена", "Вставить", NULL };
    gtk_alert_dialog_set_buttons(dialog, buttons);
    gtk_alert_dialog_set_default_button(dialog, 0);
    gtk_alert_dialog_set_cancel_button(dialog, 0);
    gtk_alert_dialog_set_detail(dialog, "При вставке терминал может сразу выполнить одну или несколько команд.");
    g_object_set_data_full(G_OBJECT(dialog), "paste-text", g_steal_pointer(&text), g_free);
    GtkRoot *root = gtk_widget_get_root(GTK_WIDGET(terminal));
    gtk_alert_dialog_choose(dialog, GTK_WINDOW(root), NULL, paste_answer, g_object_ref(terminal));
}

static void paste_clipboard(VteTerminal *terminal, gpointer data) {
    (void)data;
    if (!g_object_get_data(G_OBJECT(terminal), "confirm-paste")) return;
    g_signal_stop_emission_by_name(terminal, "paste-clipboard");
    if (!can_paste(terminal) || g_object_get_data(G_OBJECT(terminal), "paste-pending")) return;
    g_object_set_data(G_OBJECT(terminal), "paste-pending", GINT_TO_POINTER(1));
    gdk_clipboard_read_text_async(gtk_widget_get_clipboard(GTK_WIDGET(terminal)),
        NULL, clipboard_ready, g_object_ref(terminal));
}

void terminal_input_confirm_paste(VteTerminal *terminal, gboolean enabled) {
    g_object_set_data(G_OBJECT(terminal), "confirm-paste", GINT_TO_POINTER(enabled));
}

static char *file_arguments(GdkFileList *files) {
    g_autoptr(GString) args = g_string_new(NULL);
    for (GSList *it = gdk_file_list_get_files(files); it; it = it->next) {
        g_autofree char *path = g_file_get_path(it->data);
        if (!path) path = g_file_get_uri(it->data);
        if (!path || !g_utf8_validate(path, -1, NULL)) return NULL;
        /* Newlines and control keys are significant even inside shell quotes. */
        for (const char *p = path; *p; p = g_utf8_next_char(p))
            if (g_unichar_iscntrl(g_utf8_get_char(p))) return NULL;
        g_autofree char *quoted = g_shell_quote(path);
        if (args->len) g_string_append_c(args, ' ');
        g_string_append(args, quoted);
    }
    return args->len ? g_string_free(g_steal_pointer(&args), FALSE) : NULL;
}

static gboolean drop_files(GtkDropTarget *target, const GValue *value, double x, double y,
    gpointer data) {
    (void)target; (void)x; (void)y;
    VteTerminal *terminal = VTE_TERMINAL(data);
    GdkFileList *files = g_value_get_boxed(value);
    if (!files || !can_paste(terminal)) return FALSE;
    g_autofree char *args = file_arguments(files);
    if (!args) {
        gtk_widget_error_bell(GTK_WIDGET(terminal));
        return FALSE;
    }
    gtk_widget_grab_focus(GTK_WIDGET(terminal));
    vte_terminal_paste_text(terminal, args);
    return TRUE;
}

static gboolean web_address(const char *address) {
    if (!address || strpbrk(address, " \r\n\t")) return FALSE;
    g_autoptr(GUri) uri = g_uri_parse(address, G_URI_FLAGS_NONE, NULL);
    if (!uri || !g_uri_get_host(uri) || !*g_uri_get_host(uri) || g_uri_get_userinfo(uri))
        return FALSE;
    const char *scheme = g_uri_get_scheme(uri);
    return g_str_equal(scheme, "https") || g_str_equal(scheme, "http");
}

static char *link_at(VteTerminal *terminal, double x, double y) {
    g_autofree char *address = vte_terminal_check_hyperlink_at(terminal, x, y);
    if (!address) address = vte_terminal_check_match_at(terminal, x, y, NULL);
    return web_address(address) ? g_steal_pointer(&address) : NULL;
}

static void link_opened(GObject *source, GAsyncResult *result, gpointer data) {
    g_autoptr(VteTerminal) terminal = data;
    g_autoptr(GError) error = NULL;
    if (gtk_uri_launcher_launch_finish(GTK_URI_LAUNCHER(source), result, &error)) return;
    GtkRoot *root = gtk_widget_get_root(GTK_WIDGET(terminal));
    if (!root || g_error_matches(error, GTK_DIALOG_ERROR, GTK_DIALOG_ERROR_DISMISSED)) return;
    g_autoptr(GtkAlertDialog) dialog = gtk_alert_dialog_new("Не удалось открыть ссылку");
    gtk_alert_dialog_set_detail(dialog, error->message);
    gtk_alert_dialog_show(dialog, GTK_WINDOW(root));
}

static void link_answer(GObject *source, GAsyncResult *result, gpointer data) {
    g_autoptr(VteTerminal) terminal = data;
    int answer = gtk_alert_dialog_choose_finish(GTK_ALERT_DIALOG(source), result, NULL);
    GtkRoot *root = gtk_widget_get_root(GTK_WIDGET(terminal));
    if (answer != 1 || !root) return;
    const char *address = gtk_alert_dialog_get_detail(GTK_ALERT_DIALOG(source));
    g_autoptr(GtkUriLauncher) launcher = gtk_uri_launcher_new(address);
    gtk_uri_launcher_launch(launcher, GTK_WINDOW(root), NULL, link_opened, g_object_ref(terminal));
}

static void open_link(VteTerminal *terminal, const char *address) {
    /* The visible text of an OSC 8 link can differ from its destination. */
    GtkRoot *root = gtk_widget_get_root(GTK_WIDGET(terminal));
    if (!root || !web_address(address)) return;
    g_autoptr(GtkAlertDialog) dialog = gtk_alert_dialog_new("Открыть ссылку в браузере?");
    const char *buttons[] = { "Отмена", "Открыть", NULL };
    gtk_alert_dialog_set_buttons(dialog, buttons);
    gtk_alert_dialog_set_default_button(dialog, 0);
    gtk_alert_dialog_set_cancel_button(dialog, 0);
    gtk_alert_dialog_set_detail(dialog, address);
    gtk_alert_dialog_choose(dialog, GTK_WINDOW(root), NULL, link_answer, g_object_ref(terminal));
}

static void terminal_pressed(GtkGestureClick *click, int presses, double x, double y, gpointer data) {
    GdkModifierType mods = gtk_event_controller_get_current_event_state(GTK_EVENT_CONTROLLER(click));
    if (!(mods & GDK_CONTROL_MASK)) return;
    guint button = gtk_gesture_single_get_current_button(GTK_GESTURE_SINGLE(click));
    if (button == GDK_BUTTON_MIDDLE) {
        /* Claim the press before VTE pastes the primary selection. */
        gtk_gesture_set_state(GTK_GESTURE(click), GTK_EVENT_SEQUENCE_CLAIMED);
        gtk_widget_activate_action(GTK_WIDGET(data), "win.zoom-reset", NULL);
        return;
    }
    if (button != GDK_BUTTON_PRIMARY || presses != 1) return;
    VteTerminal *terminal = VTE_TERMINAL(data);
    g_autofree char *address = link_at(terminal, x, y);
    if (!address) return;
    gtk_gesture_set_state(GTK_GESTURE(click), GTK_EVENT_SEQUENCE_CLAIMED);
    open_link(terminal, address);
}

static void link_action(GSimpleAction *action, GVariant *parameter, gpointer data) {
    const char *address = g_variant_get_string(parameter, NULL);
    if (g_str_equal(g_action_get_name(G_ACTION(action)), "open"))
        open_link(VTE_TERMINAL(data), address);
    else
        gdk_clipboard_set_text(gtk_widget_get_clipboard(GTK_WIDGET(data)), address);
}

static void setup_context_menu(VteTerminal *terminal, const VteEventContext *context, gpointer data) {
    if (!context) return;
    double x, y;
    g_autofree char *address = vte_event_context_get_coordinates(context, &x, &y)
        ? link_at(terminal, x, y) : NULL;
    if (!address) {
        vte_terminal_set_context_menu_model(terminal, G_MENU_MODEL(data));
        return;
    }
    g_autoptr(GMenu) menu = g_menu_new();
    g_autoptr(GMenu) links = g_menu_new();
    g_autoptr(GMenuItem) open = g_menu_item_new("Открыть ссылку", NULL);
    g_autoptr(GMenuItem) copy = g_menu_item_new("Копировать ссылку", NULL);
    g_menu_item_set_action_and_target(open, "link.open", "s", address);
    g_menu_item_set_action_and_target(copy, "link.copy", "s", address);
    g_menu_append_item(links, open);
    g_menu_append_item(links, copy);
    g_menu_append_section(menu, NULL, G_MENU_MODEL(links));
    g_menu_append_section(menu, NULL, G_MENU_MODEL(data));
    vte_terminal_set_context_menu_model(terminal, G_MENU_MODEL(menu));
}

void terminal_input_init(VteTerminal *terminal, GMenuModel *menu) {
    GtkWidget *widget = GTK_WIDGET(terminal);
    g_signal_connect(terminal, "paste-clipboard", G_CALLBACK(paste_clipboard), NULL);
    GtkDropTarget *target = gtk_drop_target_new(GDK_TYPE_FILE_LIST, GDK_ACTION_COPY);
    gtk_event_controller_set_propagation_phase(GTK_EVENT_CONTROLLER(target), GTK_PHASE_CAPTURE);
    g_signal_connect(target, "drop", G_CALLBACK(drop_files), terminal);
    gtk_widget_add_controller(widget, GTK_EVENT_CONTROLLER(target));

    vte_terminal_set_allow_hyperlink(terminal, TRUE);
    VteRegex *pattern = vte_regex_new_for_match(
        "\\bhttps?://[^\\s<>\"']*[^\\s<>\"'.,;:!?)\\]}]", -1,
        VTE_REGEX_FLAGS_DEFAULT | PCRE2_MULTILINE | PCRE2_CASELESS, NULL);
    if (pattern) {
        int tag = vte_terminal_match_add_regex(terminal, pattern, 0);
        vte_terminal_match_set_cursor_name(terminal, tag, "pointer");
        vte_regex_unref(pattern);
    }
    GtkGesture *click = gtk_gesture_click_new();
    gtk_gesture_single_set_button(GTK_GESTURE_SINGLE(click), 0);
    gtk_event_controller_set_propagation_phase(GTK_EVENT_CONTROLLER(click), GTK_PHASE_CAPTURE);
    g_signal_connect(click, "pressed", G_CALLBACK(terminal_pressed), terminal);
    gtk_widget_add_controller(widget, GTK_EVENT_CONTROLLER(click));

    const GActionEntry actions[] = {
        { .name = "open", .activate = link_action, .parameter_type = "s" },
        { .name = "copy", .activate = link_action, .parameter_type = "s" }
    };
    g_autoptr(GSimpleActionGroup) group = g_simple_action_group_new();
    g_action_map_add_action_entries(G_ACTION_MAP(group), actions, G_N_ELEMENTS(actions), terminal);
    gtk_widget_insert_action_group(widget, "link", G_ACTION_GROUP(group));
    g_signal_connect_object(terminal, "setup-context-menu", G_CALLBACK(setup_context_menu), menu, 0);
}
