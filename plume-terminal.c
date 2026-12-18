#define PCRE2_CODE_UNIT_WIDTH 8
#include <locale.h>
#include <math.h>
#include <pcre2.h>
#include <sys/wait.h>
#include <unistd.h>
#include "plume-terminal-settings.h"
#include "plume-terminal-input.h"

typedef struct {
    GtkApplication *app;
    GtkWidget *window, *notebook, *find_bar, *entry;
    GtkCssProvider *style;
    GMenu *menu;
    TerminalPrefs *prefs;
    char *directory, *title;
    char **command;
    gboolean preferences, hold, confirming;
    int exit_status;
} State;

typedef struct {
    State *state;
    VteTerminal *terminal;
    GtkWidget *page, *label;
    char *directory;
    double zoom_remainder;
    GPid pid;
    gboolean command;
} Tab;

static Tab *current_tab(State *state) {
    GtkNotebook *book = GTK_NOTEBOOK(state->notebook);
    GtkWidget *page = gtk_notebook_get_nth_page(book, gtk_notebook_get_current_page(book));
    return page ? g_object_get_data(G_OBJECT(page), "tab") : NULL;
}

static void free_tab(gpointer data) {
    Tab *tab = data;
    g_free(tab->directory);
    g_free(tab);
}

static void apply_tab(Tab *tab) {
    TerminalPrefs *prefs = tab->state->prefs;
    terminal_prefs_apply(prefs, tab->terminal);
    terminal_input_confirm_paste(tab->terminal, prefs->confirm_paste);
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(tab->page), GTK_POLICY_NEVER,
        prefs->scrollbar ? GTK_POLICY_AUTOMATIC : GTK_POLICY_EXTERNAL);
}

static void reload_prefs(gpointer data) {
    State *state = data;
    g_clear_pointer(&state->prefs, terminal_prefs_free);
    state->prefs = terminal_prefs_load();
    g_autofree char *css = g_strdup_printf(
        ".terminal-page vte-terminal { padding: %dpx; }", state->prefs->padding);
    gtk_css_provider_load_from_string(state->style, css);
    GtkNotebook *book = GTK_NOTEBOOK(state->notebook);
    for (int i = 0; i < gtk_notebook_get_n_pages(book); i++) {
        GtkWidget *page = gtk_notebook_get_nth_page(book, i);
        apply_tab(g_object_get_data(G_OBJECT(page), "tab"));
    }
}

static void show_title(Tab *tab) {
    State *state = tab->state;
    const char *title = state->title ? state->title : gtk_label_get_text(GTK_LABEL(tab->label));
    gtk_window_set_title(GTK_WINDOW(state->window), title);
}

static void title_changed(VteTerminal *terminal, const char *name, gpointer data) {
    Tab *tab = data;
    if (!gtk_widget_get_root(GTK_WIDGET(terminal))) return;
    const char *title = vte_terminal_get_termprop_string(terminal, name, NULL);
    if (!title || !*title) title = "Терминал Plume";
    gtk_label_set_text(GTK_LABEL(tab->label), title);
    gtk_widget_set_tooltip_text(tab->label, title);
    if (current_tab(tab->state) == tab) show_title(tab);
}

static void find_text(State *state, gboolean backwards) {
    Tab *tab = current_tab(state);
    if (!tab) return;
    const char *text = gtk_editable_get_text(GTK_EDITABLE(state->entry));
    gtk_widget_remove_css_class(state->entry, "error");
    if (!*text) {
        vte_terminal_search_set_regex(tab->terminal, NULL, 0);
        return;
    }
    if (!vte_terminal_search_get_regex(tab->terminal)) {
        g_autofree char *escaped = g_regex_escape_string(text, -1);
        VteRegex *regex = vte_regex_new_for_search(escaped, -1,
            VTE_REGEX_FLAGS_DEFAULT | PCRE2_MULTILINE | PCRE2_CASELESS, NULL);
        if (!regex) {
            gtk_widget_add_css_class(state->entry, "error");
            return;
        }
        vte_terminal_search_set_regex(tab->terminal, regex, 0);
        vte_regex_unref(regex);
    }
    gboolean found = backwards ? vte_terminal_search_find_previous(tab->terminal) :
        vte_terminal_search_find_next(tab->terminal);
    if (!found) gtk_widget_add_css_class(state->entry, "error");
}

static void find_changed(GtkEditable *entry, gpointer data) {
    (void)entry;
    State *state = data;
    Tab *tab = current_tab(state);
    if (!tab) return;
    vte_terminal_search_set_regex(tab->terminal, NULL, 0);
    find_text(state, FALSE);
}

static void stop_search(GtkWidget *widget, gpointer data) {
    (void)widget;
    State *state = data;
    gtk_widget_set_visible(state->find_bar, FALSE);
    Tab *tab = current_tab(state);
    if (tab) {
        vte_terminal_search_set_regex(tab->terminal, NULL, 0);
        gtk_widget_grab_focus(GTK_WIDGET(tab->terminal));
    }
}

static void switch_tab(GtkNotebook *book, GtkWidget *page, guint index, gpointer data) {
    (void)book; (void)index;
    State *state = data;
    Tab *tab = g_object_get_data(G_OBJECT(page), "tab");
    show_title(tab);
    if (gtk_widget_get_visible(state->find_bar))
        find_changed(GTK_EDITABLE(state->entry), state);
    else
        gtk_widget_grab_focus(GTK_WIDGET(tab->terminal));
}

static void remove_tab(Tab *tab) {
    State *state = tab->state;
    GtkNotebook *book = GTK_NOTEBOOK(state->notebook);
    int index = gtk_notebook_page_num(book, tab->page);
    if (index < 0) return;
    if (gtk_notebook_get_n_pages(book) == 1) {
        gtk_window_destroy(GTK_WINDOW(state->window));
        return;
    }
    gtk_notebook_remove_page(book, index);
    gtk_notebook_set_show_tabs(book, gtk_notebook_get_n_pages(book) > 1);
}

static gboolean busy(Tab *tab) {
    if (tab->pid <= 0) return FALSE;
    if (tab->command) return TRUE;
    VtePty *pty = vte_terminal_get_pty(tab->terminal);
    pid_t foreground = pty ? tcgetpgrp(vte_pty_get_fd(pty)) : -1;
    return foreground > 0 && foreground != tab->pid;
}

static void close_answer(GObject *source, GAsyncResult *result, gpointer data) {
    State *state = data;
    GtkWidget *target = g_object_get_data(source, "close-target");
    int answer = gtk_alert_dialog_choose_finish(GTK_ALERT_DIALOG(source), result, NULL);
    /* A short-lived child can remove its tab while the dialog is open. */
    state->confirming = FALSE;
    if (answer != 1 || !gtk_widget_get_root(target)) return;
    if (GTK_IS_WINDOW(target)) gtk_window_destroy(GTK_WINDOW(target));
    else remove_tab(g_object_get_data(G_OBJECT(target), "tab"));
}

static void confirm_close(State *state, GtkWidget *target, const char *question) {
    if (state->confirming) return;
    state->confirming = TRUE;
    g_autoptr(GtkAlertDialog) dialog = gtk_alert_dialog_new("%s", question);
    const char *buttons[] = { "Отмена", "Закрыть", NULL };
    gtk_alert_dialog_set_detail(dialog, "Запущенные процессы могут завершиться, а несохранённые данные потеряться.");
    gtk_alert_dialog_set_buttons(dialog, buttons);
    gtk_alert_dialog_set_default_button(dialog, 0);
    gtk_alert_dialog_set_cancel_button(dialog, 0);
    g_object_set_data_full(G_OBJECT(dialog), "close-target", g_object_ref(target), g_object_unref);
    gtk_alert_dialog_choose(dialog, GTK_WINDOW(state->window), NULL, close_answer, state);
}

static void close_tab(GtkButton *button, gpointer data) {
    (void)button;
    Tab *tab = data;
    if (tab->state->prefs->confirm_close && busy(tab))
        confirm_close(tab->state, tab->page, "Закрыть вкладку с активной командой?");
    else remove_tab(tab);
}

static gboolean close_window(GtkWindow *window, gpointer data) {
    State *state = data;
    if (!state->prefs->confirm_close) return FALSE;
    int count = gtk_notebook_get_n_pages(GTK_NOTEBOOK(state->notebook));
    if (count > 1)
        confirm_close(state, GTK_WIDGET(window), "Закрыть все вкладки терминала?");
    else if (count == 1 && busy(current_tab(state)))
        confirm_close(state, GTK_WIDGET(window), "Закрыть терминал с активной командой?");
    else return FALSE;
    return TRUE;
}

static void child_exited(VteTerminal *terminal, int status, gpointer data) {
    Tab *tab = data;
    if (!gtk_widget_get_root(GTK_WIDGET(terminal))) return;
    tab->pid = 0;
    int code = WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
    if (tab->command) tab->state->exit_status = code;
    if (tab->command && tab->state->hold) {
        g_autofree char *message = g_strdup_printf("\r\nПроцесс завершён с кодом %d.\r\n", code);
        vte_terminal_feed(terminal, message, -1);
        vte_terminal_set_input_enabled(terminal, FALSE);
    } else remove_tab(tab);
}

static void spawned(VteTerminal *terminal, GPid pid, GError *error, gpointer data) {
    (void)data;
    /* VTE can finish spawning after the user closed this tab. */
    if (!terminal || !gtk_widget_get_root(GTK_WIDGET(terminal))) return;
    Tab *tab = g_object_get_data(G_OBJECT(terminal), "tab");
    if (error) {
        tab->state->exit_status = 127;
        if (tab->command && !tab->state->hold) {
            g_printerr("Не удалось запустить процесс. %s\n", error->message);
            remove_tab(tab);
            return;
        }
        g_autofree char *message = g_strdup_printf("Не удалось запустить процесс.\r\n%s\r\n"
            "Проверь настройки и открой новую вкладку (Ctrl+Shift+T).\r\n", error->message);
        vte_terminal_feed(terminal, message, -1);
        vte_terminal_set_input_enabled(terminal, FALSE);
        return;
    }
    tab->pid = pid;
}

static char *default_shell(const TerminalPrefs *prefs) {
    if (prefs->shell && g_path_is_absolute(prefs->shell)) return g_strdup(prefs->shell);
    const char *shell = g_getenv("SHELL");
    if (shell && g_path_is_absolute(shell) && g_file_test(shell, G_FILE_TEST_IS_REGULAR) &&
        g_file_test(shell, G_FILE_TEST_IS_EXECUTABLE))
        return g_strdup(shell);
    char *login = vte_get_user_shell();
    return login ? login : g_strdup("/bin/sh");
}

static char *new_directory(State *state) {
    Tab *tab = current_tab(state);
    if (tab && state->prefs->inherit_directory) {
        if (tab->pid > 0) {
            g_autofree char *link = g_strdup_printf("/proc/%d/cwd", (int)tab->pid);
            g_autofree char *cwd = g_file_read_link(link, NULL);
            if (cwd && g_file_test(cwd, G_FILE_TEST_IS_DIR)) return g_steal_pointer(&cwd);
        }
        if (g_file_test(tab->directory, G_FILE_TEST_IS_DIR)) return g_strdup(tab->directory);
    }
    const char *path = state->prefs->directory;
    return g_strdup(path && g_path_is_absolute(path) && g_file_test(path, G_FILE_TEST_IS_DIR)
        ? path : g_get_home_dir());
}

static void change_zoom(Tab *tab, int steps) {
    double scale = vte_terminal_get_font_scale(tab->terminal);
    double next = steps ? (round(scale * 10) + steps) / 10 : 1.0;
    vte_terminal_set_font_scale(tab->terminal, CLAMP(next, 0.5, 3.0));
}

static void zoom_scroll_end(GtkEventControllerScroll *scroll, gpointer data) {
    (void)scroll;
    Tab *tab = data;
    tab->zoom_remainder = 0;
}

static gboolean zoom_scroll(GtkEventControllerScroll *scroll, double dx, double dy, gpointer data) {
    (void)dx;
    Tab *tab = data;
    GdkModifierType mods = gtk_event_controller_get_current_event_state(GTK_EVENT_CONTROLLER(scroll));
    if (!(mods & GDK_CONTROL_MASK) || dy == 0) {
        tab->zoom_remainder = 0;
        return FALSE;
    }
    /* Accumulate fractional wheel steps only while zooming. A discrete
     * controller would also filter ordinary smooth scrolling before VTE. */
    if (gtk_event_controller_scroll_get_unit(scroll) == GDK_SCROLL_UNIT_SURFACE)
        dy /= 32.0;
    tab->zoom_remainder -= dy;
    int steps = (int)tab->zoom_remainder;
    if (steps) {
        tab->zoom_remainder -= steps;
        change_zoom(tab, steps);
    }
    return TRUE;
}

static void new_tab(State *state, const char *directory, char **command) {
    Tab *tab = g_new0(Tab, 1);
    tab->state = state;
    tab->command = command != NULL;
    /* A command without -d inherits its caller's cwd, e.g. for relative paths. */
    tab->directory = directory ? g_strdup(directory) :
        command ? g_get_current_dir() : new_directory(state);
    tab->page = gtk_scrolled_window_new();
    gtk_widget_add_css_class(tab->page, "terminal-page");
    tab->terminal = VTE_TERMINAL(vte_terminal_new());
    GtkWidget *widget = GTK_WIDGET(tab->terminal);
    g_object_set_data_full(G_OBJECT(widget), "tab", tab, free_tab);
    g_object_set_data(G_OBJECT(tab->page), "tab", tab);
    gtk_scrolled_window_set_child(GTK_SCROLLED_WINDOW(tab->page), widget);
    vte_terminal_set_scroll_unit_is_pixels(tab->terminal, TRUE);
    terminal_input_init(tab->terminal, G_MENU_MODEL(state->menu));
    GtkEventController *wheel = gtk_event_controller_scroll_new(GTK_EVENT_CONTROLLER_SCROLL_BOTH_AXES);
    gtk_event_controller_set_propagation_phase(wheel, GTK_PHASE_CAPTURE);
    g_signal_connect(wheel, "scroll", G_CALLBACK(zoom_scroll), tab);
    g_signal_connect(wheel, "scroll-end", G_CALLBACK(zoom_scroll_end), tab);
    gtk_widget_add_controller(widget, wheel);
    vte_terminal_search_set_wrap_around(tab->terminal, TRUE);
    apply_tab(tab);

    GtkWidget *header = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    g_autofree char *name = g_filename_display_basename(tab->directory);
    tab->label = gtk_label_new(name);
    gtk_label_set_ellipsize(GTK_LABEL(tab->label), PANGO_ELLIPSIZE_END);
    gtk_label_set_max_width_chars(GTK_LABEL(tab->label), 24);
    gtk_widget_set_hexpand(tab->label, TRUE);
    gtk_box_append(GTK_BOX(header), tab->label);
    GtkWidget *close = plume_icon_button("window-close-symbolic", "Закрыть вкладку");
    gtk_box_append(GTK_BOX(header), close);
    g_signal_connect(close, "clicked", G_CALLBACK(close_tab), tab);
    GtkNotebook *book = GTK_NOTEBOOK(state->notebook);
    int index = gtk_notebook_append_page(book, tab->page, header);
    gtk_notebook_set_tab_reorderable(book, tab->page, TRUE);
    gtk_notebook_set_show_tabs(book, index > 0);
    gtk_notebook_set_current_page(book, index);
    gtk_widget_grab_focus(widget);
    g_signal_connect(widget, "child-exited", G_CALLBACK(child_exited), tab);
    g_signal_connect(widget, "termprop-changed::" VTE_TERMPROP_XTERM_TITLE, G_CALLBACK(title_changed), tab);
    g_autofree char *shell = default_shell(state->prefs);
    char *argv[] = { shell, NULL };
    vte_terminal_spawn_async(tab->terminal, VTE_PTY_DEFAULT, tab->directory,
        command ? command : argv, NULL, G_SPAWN_SEARCH_PATH, NULL, NULL, NULL,
        -1, NULL, spawned, NULL);
}

static void activate_action(GSimpleAction *action, GVariant *parameter, gpointer data) {
    (void)parameter;
    State *state = data;
    Tab *tab = current_tab(state);
    if (!tab) return;
    const char *name = g_action_get_name(G_ACTION(action));
    VteTerminal *terminal = tab->terminal;
    if (g_str_equal(name, "new-tab")) {
        stop_search(NULL, state);
        new_tab(state, NULL, NULL);
    } else if (g_str_equal(name, "new-window")) {
        g_autofree char *directory = new_directory(state);
        g_autofree char *arg = g_strconcat("--directory=", directory, NULL);
        plume_start("plume-terminal", arg);
    } else if (g_str_equal(name, "close-tab")) {
        close_tab(NULL, tab);
    } else if (g_str_equal(name, "previous") || g_str_equal(name, "next")) {
        GtkNotebook *book = GTK_NOTEBOOK(state->notebook);
        int count = gtk_notebook_get_n_pages(book);
        int step = g_str_equal(name, "next") ? 1 : -1;
        gtk_notebook_set_current_page(book, (gtk_notebook_get_current_page(book) + count + step) % count);
    } else if (g_str_equal(name, "copy")) {
        if (vte_terminal_get_has_selection(terminal))
            vte_terminal_copy_clipboard_format(terminal, VTE_FORMAT_TEXT);
    } else if (g_str_equal(name, "paste")) {
        vte_terminal_paste_clipboard(terminal);
    } else if (g_str_equal(name, "select-all")) {
        vte_terminal_select_all(terminal);
    } else if (g_str_equal(name, "find")) {
        gtk_widget_set_visible(state->find_bar, TRUE);
        gtk_widget_grab_focus(state->entry);
        gtk_editable_select_region(GTK_EDITABLE(state->entry), 0, -1);
        find_changed(GTK_EDITABLE(state->entry), state);
    } else if (g_str_has_prefix(name, "zoom-")) {
        tab->zoom_remainder = 0;
        if (g_str_equal(name, "zoom-in")) change_zoom(tab, 1);
        else if (g_str_equal(name, "zoom-out")) change_zoom(tab, -1);
        else change_zoom(tab, 0);
    } else if (g_str_equal(name, "preferences")) {
        terminal_prefs_show(state->app, state->window);
    }
}

static void install_actions(State *state) {
    static const struct {
        const char *name, *label, *accel, *second;
    } actions[] = {
        { "new-tab", "Новая вкладка", "<Control><Shift>t", NULL },
        { "new-window", "Новое окно", "<Control><Shift>n", NULL },
        { "close-tab", "Закрыть вкладку", "<Control><Shift>w", NULL },
        { "previous", NULL, "<Control>Page_Up", "<Control><Shift>Tab" },
        { "next", NULL, "<Control>Page_Down", "<Control>Tab" },
        { "copy", "Копировать", "<Control><Shift>c", NULL },
        { "paste", "Вставить", "<Control><Shift>v", "<Shift>Insert" },
        { "select-all", "Выделить всё", "<Control><Shift>a", NULL },
        { "find", "Найти", "<Control><Shift>f", NULL },
        { "zoom-in", "Увеличить", "<Control>plus", "<Control>equal" },
        { "zoom-out", "Уменьшить", "<Control>minus", NULL },
        { "zoom-reset", "Исходный масштаб", "<Control>0", NULL },
        { "preferences", "Настройки", "<Control>comma", NULL }
    };
    state->menu = g_menu_new();
    g_autoptr(GMenu) section = NULL;
    GtkEventController *keys = gtk_shortcut_controller_new();
    gtk_event_controller_set_propagation_phase(keys, GTK_PHASE_CAPTURE);
    gtk_widget_add_controller(state->window, keys);
    for (guint i = 0; i < G_N_ELEMENTS(actions); i++) {
        const char *name = actions[i].name;
        g_autoptr(GSimpleAction) action = g_simple_action_new(name, NULL);
        g_signal_connect(action, "activate", G_CALLBACK(activate_action), state);
        g_action_map_add_action(G_ACTION_MAP(state->window), G_ACTION(action));
        g_autofree char *id = g_strconcat("win.", name, NULL);
        const char *accels[] = { actions[i].accel, actions[i].second, NULL };
        gtk_application_set_accels_for_action(state->app, id, accels);
        /* Handle terminal shortcuts before VTE sends keystrokes to the PTY. */
        for (int j = 0; accels[j]; j++) {
            GtkShortcut *shortcut = gtk_shortcut_new(gtk_shortcut_trigger_parse_string(accels[j]),
                gtk_named_action_new(id));
            gtk_shortcut_controller_add_shortcut(GTK_SHORTCUT_CONTROLLER(keys), shortcut);
        }
        if (!actions[i].label) continue;
        if (!section || g_str_equal(name, "copy") || g_str_equal(name, "zoom-in") ||
            g_str_equal(name, "preferences")) {
            g_clear_object(&section);
            section = g_menu_new();
            g_menu_append_section(state->menu, NULL, G_MENU_MODEL(section));
        }
        g_menu_append(section, actions[i].label, id);
    }
}

static void find_next(GtkWidget *widget, gpointer data) {
    (void)widget;
    find_text(data, FALSE);
}

static void find_previous(GtkWidget *widget, gpointer data) {
    (void)widget;
    find_text(data, TRUE);
}

static GtkWidget *make_find_bar(State *state) {
    GtkWidget *bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_add_css_class(bar, "terminal-search");
    gtk_widget_set_visible(bar, FALSE);
    GtkWidget *entry = state->entry = gtk_search_entry_new();
    g_object_set(entry, "placeholder-text", "Найти в терминале", NULL);
    gtk_widget_set_hexpand(entry, TRUE);
    GtkWidget *previous = plume_icon_button("go-up-symbolic", "Предыдущее совпадение");
    GtkWidget *next = plume_icon_button("go-down-symbolic", "Следующее совпадение");
    GtkWidget *close = plume_icon_button("window-close-symbolic", "Закрыть поиск (Esc)");
    gtk_box_append(GTK_BOX(bar), entry);
    gtk_box_append(GTK_BOX(bar), previous);
    gtk_box_append(GTK_BOX(bar), next);
    gtk_box_append(GTK_BOX(bar), close);
    g_signal_connect(entry, "changed", G_CALLBACK(find_changed), state);
    g_signal_connect(entry, "activate", G_CALLBACK(find_next), state);
    g_signal_connect(entry, "next-match", G_CALLBACK(find_next), state);
    g_signal_connect(entry, "previous-match", G_CALLBACK(find_previous), state);
    g_signal_connect(entry, "stop-search", G_CALLBACK(stop_search), state);
    g_signal_connect(previous, "clicked", G_CALLBACK(find_previous), state);
    g_signal_connect(next, "clicked", G_CALLBACK(find_next), state);
    g_signal_connect(close, "clicked", G_CALLBACK(stop_search), state);
    return bar;
}

static GtkWidget *header_button(const char *icon, const char *tip, const char *action) {
    GtkWidget *button = plume_icon_button(icon, tip);
    gtk_actionable_set_action_name(GTK_ACTIONABLE(button), action);
    return button;
}

static void activate(GtkApplication *app, gpointer data) {
    State *state = data;
    plume_style_install(app);
    plume_stylesheet("terminal.css");
    if (state->preferences) {
        terminal_prefs_show(app, NULL);
        return;
    }
    state->window = plume_app_window(app);
    gtk_widget_add_css_class(state->window, "plume-terminal");
    gtk_window_set_default_size(GTK_WINDOW(state->window), 874, 556);
    gtk_window_set_icon_name(GTK_WINDOW(state->window), "plume-terminal");
    install_actions(state);
    GtkWidget *header = plume_header_bar();
    gtk_window_set_titlebar(GTK_WINDOW(state->window), header);
    gtk_header_bar_pack_start(GTK_HEADER_BAR(header), header_button("list-add-symbolic",
        "Новая вкладка (Ctrl+Shift+T)", "win.new-tab"));
    GtkWidget *menu = gtk_menu_button_new();
    gtk_menu_button_set_icon_name(GTK_MENU_BUTTON(menu), "open-menu-symbolic");
    gtk_menu_button_set_menu_model(GTK_MENU_BUTTON(menu), G_MENU_MODEL(state->menu));
    gtk_widget_set_tooltip_text(menu, "Меню терминала");
    gtk_header_bar_pack_end(GTK_HEADER_BAR(header), menu);
    gtk_header_bar_pack_end(GTK_HEADER_BAR(header), header_button("preferences-system-symbolic",
        "Настройки терминала (Ctrl+,)", "win.preferences"));
    gtk_header_bar_pack_end(GTK_HEADER_BAR(header), header_button("system-search-symbolic",
        "Найти (Ctrl+Shift+F)", "win.find"));

    GtkWidget *box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    gtk_window_set_child(GTK_WINDOW(state->window), box);
    state->find_bar = make_find_bar(state);
    gtk_box_append(GTK_BOX(box), state->find_bar);
    state->notebook = gtk_notebook_new();
    gtk_notebook_set_show_border(GTK_NOTEBOOK(state->notebook), FALSE);
    gtk_notebook_set_scrollable(GTK_NOTEBOOK(state->notebook), TRUE);
    gtk_widget_set_vexpand(state->notebook, TRUE);
    gtk_box_append(GTK_BOX(box), state->notebook);
    g_signal_connect_after(state->notebook, "switch-page", G_CALLBACK(switch_tab), state);
    g_signal_connect(state->window, "close-request", G_CALLBACK(close_window), state);
    state->style = gtk_css_provider_new();
    gtk_style_context_add_provider_for_display(gdk_display_get_default(), GTK_STYLE_PROVIDER(state->style),
        GTK_STYLE_PROVIDER_PRIORITY_USER + 4);
    reload_prefs(state);
    plume_watch(G_OBJECT(state->window), "terminal.ini", reload_prefs, state);
    plume_watch(G_OBJECT(state->window), "theme.ini", reload_prefs, state);
    new_tab(state, state->directory, state->command);
    gtk_window_present(GTK_WINDOW(state->window));
}

int main(int argc, char **argv) {
    /* GOption converts string arguments before GtkApplication sets the locale. */
    setlocale(LC_ALL, "");
    State state = {0};
    g_autofree char *directory = NULL;
    g_autofree char *title = NULL;
    g_auto(GStrv) command = NULL;
    GOptionEntry options[] = {
        { "directory", 'd', 0, G_OPTION_ARG_FILENAME, &directory, "Рабочая папка", "ПУТЬ" },
        { "working-directory", 0, G_OPTION_FLAG_HIDDEN, G_OPTION_ARG_FILENAME, &directory, NULL, "ПУТЬ" },
        { "title", 't', 0, G_OPTION_ARG_STRING, &title, "Заголовок окна", "ТЕКСТ" },
        { "hold", 0, 0, G_OPTION_ARG_NONE, &state.hold, "Оставить вкладку после выполнения команды", NULL },
        { "preferences", 0, 0, G_OPTION_ARG_NONE, &state.preferences, "Открыть настройки терминала", NULL },
        { NULL }
    };
    /* The rest of argv belongs to the child. Never parse its flags as our
     * options or join the arguments into a shell command. */
    for (int i = 1; i < argc; i++) {
        if (g_str_equal(argv[i], "--directory") || g_str_equal(argv[i], "--working-directory") ||
            g_str_equal(argv[i], "-d") || g_str_equal(argv[i], "--title") || g_str_equal(argv[i], "-t")) {
            i++;
            continue;
        }
        if (g_str_equal(argv[i], "-e") || g_str_equal(argv[i], "--execute") || g_str_equal(argv[i], "--")) {
            if (i + 1 == argc || !*argv[i + 1]) {
                g_printerr("Укажи команду после %s.\n", argv[i]);
                return 2;
            }
            command = g_strdupv(argv + i + 1);
            argv[i] = NULL;
            argc = i;
            break;
        }
    }
    g_autoptr(GOptionContext) context = g_option_context_new("[-e КОМАНДА [АРГУМЕНТЫ…]]");
    g_option_context_set_description(context,
        "После -e, --execute или -- передай программу и её аргументы.\n"
        "Для запуска команды с относительными путями используется текущая папка.");
    g_option_context_add_main_entries(context, options, NULL);
    g_autoptr(GError) error = NULL;
    if (!g_option_context_parse(context, &argc, &argv, &error)) {
        g_printerr("%s\n", error->message);
        return 2;
    }
    if (argc != 1 || (state.preferences && (directory || title || command || state.hold)) ||
        (state.hold && !command)) {
        g_printerr("Проверь параметры запуска. Справка доступна по команде plume-terminal --help.\n");
        return 2;
    }
    if (directory && (!*directory || !g_file_test(directory, G_FILE_TEST_IS_DIR))) {
        g_printerr("Папка «%s» недоступна.\n", directory);
        return 2;
    }
    g_autofree char *path = directory ? g_canonicalize_filename(directory, NULL) : NULL;
    state.command = command;
    state.title = title;
    state.directory = path;
    g_set_application_name("Терминал Plume");
    g_autoptr(GtkApplication) app = gtk_application_new("org.plume.Terminal", G_APPLICATION_NON_UNIQUE);
    state.app = app;
    g_signal_connect(app, "activate", G_CALLBACK(activate), &state);
    int result = g_application_run(G_APPLICATION(app), argc, argv);
    g_clear_object(&state.style);
    g_clear_object(&state.menu);
    g_clear_pointer(&state.prefs, terminal_prefs_free);
    return result ? result : state.exit_status;
}
