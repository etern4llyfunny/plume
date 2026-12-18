#pragma once

#include <gtk/gtk.h>

typedef struct {
    gboolean light;
    char accent[8];
} PlumeTheme;

typedef enum {
    PLUME_TOP, PLUME_BOTTOM, PLUME_LEFT, PLUME_RIGHT
} PlumeEdge;

typedef void (*PlumeChanged)(gpointer data);

char *plume_pref(const char *file, const char *key, const char *fallback);
gboolean plume_set_pref(const char *file, const char *key, const char *value, GError **error);
PlumeTheme plume_theme(void);
char **plume_ui_fonts(void);
char *plume_ui_font(void);
char *plume_root(void);
char *plume_default_wallpaper(gboolean light);
gboolean plume_set_wallpaper(const char *path, GError **error);
GdkPixbuf *plume_load_image(const char *path, GError **error);
GdkTexture *plume_texture_from_pixbuf(GdkPixbuf *pixbuf);
gboolean plume_valid_color(const char *hex);
PlumeEdge plume_panel_edge(void);
GPtrArray *plume_read_pins(void);
gboolean plume_toggle_pin(const char *desktop_id, GError **error);
void plume_watch(GObject *owner, const char *file, PlumeChanged callback, gpointer data);
void plume_style_install(GtkApplication *app);
void plume_stylesheet(const char *name);
GtkWidget *plume_app_window(GtkApplication *app);
GtkWidget *plume_dialog_window(GtkWidget *parent, const char *title, int width, int height);
GtkWidget *plume_header_bar(void);
GtkWidget *plume_label(const char *text, const char *style);
GtkWidget *plume_icon_button(const char *icon, const char *label);
GtkWidget *plume_action(const char *icon, const char *title, const char *hint);
gboolean plume_start(const char *program, const char *arg);
typedef void (*PlumeResult)(const char *output, gpointer data);
void plume_query(GtkWidget *owner, const char *const argv[], PlumeResult complete, gpointer data);
