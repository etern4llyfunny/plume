#define PCRE2_CODE_UNIT_WIDTH 8
#include <pcre2.h>
#include <sys/wait.h>
#include <unistd.h>
#include "plume-terminal-settings.h"
#include "plume-terminal-input.h"

TerminalPrefs *plume_term_prefs_load(void) {
    return terminal_prefs_load();
}

void plume_term_prefs_free(TerminalPrefs *prefs) {
    terminal_prefs_free(prefs);
}

int plume_term_prefs_padding(const TerminalPrefs *prefs) {
    return prefs->padding;
}

const char *plume_term_prefs_shell(const TerminalPrefs *prefs) {
    return prefs->shell;
}

const char *plume_term_prefs_directory(const TerminalPrefs *prefs) {
    return prefs->directory;
}

gboolean plume_term_prefs_inherit_directory(const TerminalPrefs *prefs) {
    return prefs->inherit_directory;
}

gboolean plume_term_prefs_confirm_close(const TerminalPrefs *prefs) {
    return prefs->confirm_close;
}

void plume_term_prefs_apply(const TerminalPrefs *prefs, GtkWidget *terminal, GtkWidget *page) {
    VteTerminal *term = VTE_TERMINAL(terminal);
    terminal_prefs_apply(prefs, term);
    terminal_input_confirm_paste(term, prefs->confirm_paste);
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(page), GTK_POLICY_NEVER,
        prefs->scrollbar ? GTK_POLICY_AUTOMATIC : GTK_POLICY_EXTERNAL);
}

void plume_term_prefs_show(GtkApplication *app, GtkWidget *parent) {
    terminal_prefs_show(app, parent);
}

GtkWidget *plume_term_new(GMenuModel *menu) {
    GtkWidget *widget = vte_terminal_new();
    VteTerminal *term = VTE_TERMINAL(widget);
    vte_terminal_set_scroll_unit_is_pixels(term, TRUE);
    terminal_input_init(term, menu);
    vte_terminal_search_set_wrap_around(term, TRUE);
    return widget;
}

char *plume_term_user_shell(void) {
    return vte_get_user_shell();
}

double plume_term_font_scale(GtkWidget *terminal) {
    return vte_terminal_get_font_scale(VTE_TERMINAL(terminal));
}

void plume_term_set_font_scale(GtkWidget *terminal, double scale) {
    vte_terminal_set_font_scale(VTE_TERMINAL(terminal), scale);
}

void plume_term_copy(GtkWidget *terminal) {
    VteTerminal *term = VTE_TERMINAL(terminal);
    if (vte_terminal_get_has_selection(term))
        vte_terminal_copy_clipboard_format(term, VTE_FORMAT_TEXT);
}

void plume_term_paste(GtkWidget *terminal) {
    vte_terminal_paste_clipboard(VTE_TERMINAL(terminal));
}

void plume_term_select_all(GtkWidget *terminal) {
    vte_terminal_select_all(VTE_TERMINAL(terminal));
}

void plume_term_feed(GtkWidget *terminal, const char *text) {
    vte_terminal_feed(VTE_TERMINAL(terminal), text, -1);
}

void plume_term_set_input_enabled(GtkWidget *terminal, gboolean enabled) {
    vte_terminal_set_input_enabled(VTE_TERMINAL(terminal), enabled);
}

void plume_term_search_clear(GtkWidget *terminal) {
    vte_terminal_search_set_regex(VTE_TERMINAL(terminal), NULL, 0);
}

gboolean plume_term_search(GtkWidget *terminal, const char *text, gboolean backwards) {
    VteTerminal *term = VTE_TERMINAL(terminal);
    if (!text || !*text) {
        vte_terminal_search_set_regex(term, NULL, 0);
        return FALSE;
    }
    if (!vte_terminal_search_get_regex(term)) {
        g_autofree char *escaped = g_regex_escape_string(text, -1);
        VteRegex *regex = vte_regex_new_for_search(escaped, -1,
            VTE_REGEX_FLAGS_DEFAULT | PCRE2_MULTILINE | PCRE2_CASELESS, NULL);
        if (!regex) return FALSE;
        vte_terminal_search_set_regex(term, regex, 0);
        vte_regex_unref(regex);
    }
    return backwards ? vte_terminal_search_find_previous(term)
                     : vte_terminal_search_find_next(term);
}

gboolean plume_term_is_busy(GtkWidget *terminal, int pid, gboolean is_command) {
    if (pid <= 0) return FALSE;
    if (is_command) return TRUE;
    VtePty *pty = vte_terminal_get_pty(VTE_TERMINAL(terminal));
    pid_t foreground = pty ? tcgetpgrp(vte_pty_get_fd(pty)) : -1;
    return foreground > 0 && foreground != pid;
}

typedef struct {
    void (*callback)(void *, int);
    void (*destroy)(void *);
    void *data;
} ExitClosure;

static void exit_trampoline(VteTerminal *terminal, int status, gpointer user_data) {
    (void)terminal;
    ExitClosure *closure = user_data;
    int code = WIFEXITED(status) ? WEXITSTATUS(status) : 128 + WTERMSIG(status);
    closure->callback(closure->data, code);
}

static void free_exit_closure(gpointer user_data, GClosure *unused) {
    (void)unused;
    ExitClosure *closure = user_data;
    closure->destroy(closure->data);
    g_free(closure);
}

void plume_term_connect_exit(GtkWidget *terminal, void (*callback)(void *, int),
                             void (*destroy)(void *), void *data) {
    ExitClosure *closure = g_new(ExitClosure, 1);
    closure->callback = callback;
    closure->destroy = destroy;
    closure->data = data;
    g_signal_connect_data(terminal, "child-exited", G_CALLBACK(exit_trampoline),
                          closure, free_exit_closure, 0);
}

typedef struct {
    void (*callback)(void *, const char *);
    void (*destroy)(void *);
    void *data;
} TitleClosure;

static void title_trampoline(VteTerminal *terminal, const char *name, gpointer user_data) {
    if (!gtk_widget_get_root(GTK_WIDGET(terminal))) return;
    TitleClosure *closure = user_data;
    const char *title = vte_terminal_get_termprop_string(terminal, name, NULL);
    closure->callback(closure->data, title ? title : "");
}

static void free_title_closure(gpointer user_data, GClosure *unused) {
    (void)unused;
    TitleClosure *closure = user_data;
    closure->destroy(closure->data);
    g_free(closure);
}

void plume_term_connect_title(GtkWidget *terminal, void (*callback)(void *, const char *),
                              void (*destroy)(void *), void *data) {
    TitleClosure *closure = g_new(TitleClosure, 1);
    closure->callback = callback;
    closure->destroy = destroy;
    closure->data = data;
    g_signal_connect_data(terminal, "termprop-changed::" VTE_TERMPROP_XTERM_TITLE,
                          G_CALLBACK(title_trampoline), closure, free_title_closure, 0);
}

typedef struct {
    void (*callback)(void *, int, const char *);
    void (*destroy)(void *);
    void *data;
} SpawnClosure;

static void spawn_trampoline(VteTerminal *terminal, GPid pid, GError *error, gpointer user_data) {
    SpawnClosure *closure = user_data;
    /* VTE can finish spawning after the user closed this tab. */
    if (terminal && gtk_widget_get_root(GTK_WIDGET(terminal))) {
        closure->callback(closure->data, (int)pid, error ? error->message : NULL);
    } else {
        closure->destroy(closure->data);
    }
    g_free(closure);
}

void plume_term_spawn(GtkWidget *terminal, const char *directory, const char *const *argv,
                      void (*callback)(void *, int, const char *),
                      void (*destroy)(void *), void *data) {
    SpawnClosure *closure = g_new(SpawnClosure, 1);
    closure->callback = callback;
    closure->destroy = destroy;
    closure->data = data;
    vte_terminal_spawn_async(VTE_TERMINAL(terminal), VTE_PTY_DEFAULT, directory,
        (char **)argv, NULL, G_SPAWN_SEARCH_PATH, NULL, NULL, NULL,
        -1, NULL, spawn_trampoline, closure);
}
