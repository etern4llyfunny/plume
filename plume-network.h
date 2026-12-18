#pragma once
#include "plume-ui.h"

GtkWidget *plume_network_new(gboolean wireless, gboolean compact);
GtkWidget *plume_bluetooth_new(gboolean compact);
GtkWidget *plume_device_row(const char *icon, const char *name, const char *detail, GtkWidget *action);
