#include <wayfire/plugin.hpp>
#include <wayfire/core.hpp>
#include <wayfire/toplevel.hpp>
#include <wayfire/toplevel-view.hpp>
#include <wayfire/view.hpp>
#include <wayfire/window-manager.hpp>
#include <wayfire/scene.hpp>
#include <wayfire/scene-input.hpp>
#include <wayfire/scene-render.hpp>
#include <wayfire/scene-operations.hpp>
#include <wayfire/signal-definitions.hpp>
#include <wayfire/option-wrapper.hpp>
#include <wayfire/matcher.hpp>
#include <wayfire/txn/transaction-manager.hpp>
#include <wayfire/plugins/common/cairo-util.hpp>
#include <wayfire/plugins/common/shared-core-data.hpp>
#include <wayfire/plugins/ipc/ipc-method-repository.hpp>
#include <wayfire/seat.hpp>
#include <wayfire/util.hpp>
extern "C" {
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/interfaces/wlr_keyboard.h>
}

#include <linux/input-event-codes.h>
#include <xkbcommon/xkbcommon.h>
#include <cairo.h>
#include <pango/pangocairo.h>

#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <memory>
#include <sstream>
#include <string>
#include <vector>

namespace plume_decor {

enum ButtonKind {
    BTN_NONE = 0,
    BTN_MINIMIZE,
    BTN_MAXIMIZE,
    BTN_CLOSE,
};

struct ButtonRect {
    ButtonKind kind;
    wf::geometry_t box; /* relative to outer top-left (0, 0) */
};

struct DecorOptions {
    wf::option_wrapper_t<std::string> font{"plumedecor/font"};
    wf::option_wrapper_t<int> font_size{"plumedecor/font_size"};
    wf::option_wrapper_t<wf::color_t> font_color{"plumedecor/font_color"};
    wf::option_wrapper_t<int> title_height{"plumedecor/title_height"};
    wf::option_wrapper_t<int> border_size{"plumedecor/border_size"};
    wf::option_wrapper_t<std::string> button_order{"plumedecor/button_order"};
    wf::option_wrapper_t<wf::color_t> active_color{"plumedecor/active_color"};
    wf::option_wrapper_t<wf::color_t> inactive_color{"plumedecor/inactive_color"};
    wf::option_wrapper_t<wf::color_t> border_color{"plumedecor/border_color"};
};

static void rounded_rect(cairo_t *cr, double x, double y, double w, double h, double r) {
    if (r <= 0.0) {
        cairo_rectangle(cr, x, y, w, h);
        return;
    }
    const double pi = 3.14159265358979323846;
    r = std::min({r, w * 0.5, h * 0.5});
    cairo_new_sub_path(cr);
    cairo_arc(cr, x + w - r, y + r, r, -pi * 0.5, 0.0);
    cairo_arc(cr, x + w - r, y + h - r, r, 0.0, pi * 0.5);
    cairo_arc(cr, x + r, y + h - r, r, pi * 0.5, pi);
    cairo_arc(cr, x + r, y + r, r, pi, pi * 1.5);
    cairo_close_path(cr);
}

class PlumeDecorationNode : public wf::scene::node_t,
                            public wf::pointer_interaction_t,
                            public wf::touch_interaction_t {
  public:
    std::weak_ptr<wf::toplevel_view_interface_t> weak_view;
    DecorOptions *opts;

    wf::decoration_margins_t margins{0, 0, 0, 0};
    wf::dimensions_t outer_size{0, 0};
    std::vector<ButtonRect> buttons;

    ButtonKind hovered_btn = BTN_NONE;
    ButtonKind pressed_btn = BTN_NONE;
    bool pointer_down = false;
    bool action_Dispatched = false;
    wf::pointf_t press_local{0, 0};
    uint32_t last_title_click_ms = 0;
    wf::pointf_t last_title_click_pos{0, 0};

    wf::owned_texture_t title_tex;
    bool tex_dirty = true;
    float cached_scale = 1.0f;

    wf::signal::connection_t<wf::view_title_changed_signal> on_title_changed;
    wf::signal::connection_t<wf::view_activated_state_signal> on_activated;
    wf::signal::connection_t<wf::view_geometry_changed_signal> on_geometry_changed;
    wf::signal::connection_t<wf::view_fullscreen_signal> on_fullscreen;

    PlumeDecorationNode(wayfire_toplevel_view view, DecorOptions *options)
        : node_t(false), weak_view(view->weak_from_this()), opts(options) {
        on_title_changed = [this] (wf::view_title_changed_signal *) {
            invalidate_titlebar();
        };
        on_activated = [this] (wf::view_activated_state_signal *) {
            invalidate_titlebar();
        };
        on_geometry_changed = [this] (wf::view_geometry_changed_signal *) {
            sync_from_view();
        };
        on_fullscreen = [this] (wf::view_fullscreen_signal *) {
            sync_from_view();
        };

        view->connect(&on_title_changed);
        view->connect(&on_activated);
        view->connect(&on_geometry_changed);
        view->connect(&on_fullscreen);
        rebuild_buttons();
    }

    std::string stringify() const override {
        return "plume-decoration";
    }

    wf::pointer_interaction_t& pointer_interaction() override {
        return *this;
    }

    wf::touch_interaction_t& touch_interaction() override {
        return *this;
    }

    wf::geometry_t get_bounding_box() override {
        return wf::construct_box({-margins.left, -margins.top}, outer_size);
    }

    void invalidate_titlebar() {
        tex_dirty = true;
        if (outer_size.width > 0 && margins.top > 0) {
            wf::scene::damage_node(shared_from_this(), get_bounding_box());
        }
    }

    void sync_from_view() {
        auto view = weak_view.lock();
        if (!view) return;
        const auto& cur = view->toplevel()->current();
        wf::dimensions_t new_size = wf::dimensions(cur.geometry);
        bool changed = (new_size != outer_size) ||
            (cur.margins.left != margins.left) ||
            (cur.margins.right != margins.right) ||
            (cur.margins.top != margins.top) ||
            (cur.margins.bottom != margins.bottom);
        if (!changed) return;

        if (outer_size.width > 0 && outer_size.height > 0) {
            wf::scene::damage_node(shared_from_this(), get_bounding_box());
        }
        margins = cur.margins;
        outer_size = new_size;
        rebuild_buttons();
        tex_dirty = true;
        wf::scene::update(shared_from_this(),
            wf::scene::update_flag::GEOMETRY | wf::scene::update_flag::INPUT_STATE);
        if (outer_size.width > 0 && outer_size.height > 0) {
            wf::scene::damage_node(shared_from_this(), get_bounding_box());
        }
    }

    void rebuild_buttons() {
        buttons.clear();
        if (margins.top <= 0 || outer_size.width <= 0) return;

        std::vector<ButtonKind> order;
        std::stringstream ss((std::string)opts->button_order);
        std::string token;
        while (ss >> token) {
            if (token == "minimize") order.push_back(BTN_MINIMIZE);
            else if (token == "maximize") order.push_back(BTN_MAXIMIZE);
            else if (token == "close") order.push_back(BTN_CLOSE);
        }

        const double top_border = margins.left; /* 0 when maximized, border when windowed */
        const double bar_h = std::max(1.0, margins.top - top_border);
        const double btn_w = 32.0;
        const double btn_h = std::min(26.0, std::max(18.0, bar_h - 8.0));
        const double gap = 2.0;
        const double right_pad = 5.0 + margins.right;
        const double y = top_border + (bar_h - btn_h) * 0.5;

        double cursor_right = outer_size.width - right_pad;
        for (auto it = order.rbegin(); it != order.rend(); ++it) {
            double x = cursor_right - btn_w;
            if (x < margins.left + 24.0) break;
            buttons.push_back({*it, {x, y, btn_w, btn_h}});
            cursor_right = x - gap;
        }
        std::reverse(buttons.begin(), buttons.end());
    }

    /* Convert surface_root_node local point to outer-frame coordinates (0, 0 at top-left of frame) */
    wf::pointf_t to_frame(wf::pointf_t local) const {
        return {local.x + margins.left, local.y + margins.top};
    }

    ButtonKind button_at(wf::pointf_t frame_pt) const {
        for (const auto& b : buttons) {
            if (b.box & frame_pt) return b.kind;
        }
        return BTN_NONE;
    }

    uint32_t resize_edges_at(wf::pointf_t frame_pt) const {
        auto view = weak_view.lock();
        if (!view || view->pending_tiled_edges() == wf::TILED_EDGES_ALL) return 0;

        const double w = outer_size.width;
        const double h = outer_size.height;
        const double corner = 12.0;
        const double top_grip = std::max(4.0, margins.left + 3.0);

        bool on_left = (margins.left > 0) && (frame_pt.x < std::max(margins.left + 2.0, 5.0));
        bool on_right = (margins.right > 0) && (frame_pt.x >= w - std::max(margins.right + 2.0, 5.0));
        bool on_bottom = (margins.bottom > 0) && (frame_pt.y >= h - std::max(margins.bottom + 2.0, 5.0));
        bool on_top = (frame_pt.y < top_grip) && (button_at(frame_pt) == BTN_NONE);

        if (!on_left && !on_right && !on_bottom && !on_top) return 0;

        uint32_t edges = 0;
        if (on_top || ((on_left || on_right) && frame_pt.y < corner)) edges |= WLR_EDGE_TOP;
        else if (on_bottom || ((on_left || on_right) && frame_pt.y >= h - corner)) edges |= WLR_EDGE_BOTTOM;

        if (on_left || ((on_top || on_bottom) && frame_pt.x < corner)) edges |= WLR_EDGE_LEFT;
        else if (on_right || ((on_top || on_bottom) && frame_pt.x >= w - corner)) edges |= WLR_EDGE_RIGHT;

        return edges;
    }

    static const char *cursor_for_edges(uint32_t edges) {
        if (edges == (WLR_EDGE_TOP | WLR_EDGE_LEFT)) return "nw-resize";
        if (edges == (WLR_EDGE_TOP | WLR_EDGE_RIGHT)) return "ne-resize";
        if (edges == (WLR_EDGE_BOTTOM | WLR_EDGE_LEFT)) return "sw-resize";
        if (edges == (WLR_EDGE_BOTTOM | WLR_EDGE_RIGHT)) return "se-resize";
        if (edges == WLR_EDGE_TOP) return "n-resize";
        if (edges == WLR_EDGE_BOTTOM) return "s-resize";
        if (edges == WLR_EDGE_LEFT) return "w-resize";
        if (edges == WLR_EDGE_RIGHT) return "e-resize";
        return "default";
    }

    std::optional<wf::scene::input_node_t> find_node_at(const wf::pointf_t& at) override {
        if (!is_enabled() || outer_size.width <= 0 || outer_size.height <= 0) {
            return {};
        }
        if (margins.top <= 0 && margins.left <= 0 && margins.right <= 0 && margins.bottom <= 0) {
            return {};
        }
        wf::geometry_t outer = get_bounding_box();
        if (!(outer & at)) return {};

        double client_w = std::max(0.0, outer_size.width - margins.left - margins.right);
        double client_h = std::max(0.0, outer_size.height - margins.top - margins.bottom);
        wf::geometry_t inner{0.0, 0.0, client_w, client_h};
        if (inner & at) return {};

        return wf::scene::input_node_t{this, at};
    }

    void update_hover(wf::pointf_t local) {
        wf::pointf_t fp = to_frame(local);
        ButtonKind btn = button_at(fp);
        if (btn != hovered_btn) {
            hovered_btn = btn;
            invalidate_titlebar();
        }
        if (!pointer_down) {
            uint32_t edges = (btn == BTN_NONE) ? resize_edges_at(fp) : 0;
            wf::get_core().set_cursor(cursor_for_edges(edges));
        }
    }

    void trigger_button(ButtonKind kind) {
        auto view = weak_view.lock();
        if (!view) return;
        wayfire_toplevel_view tv{view.get()};
        if (kind == BTN_MINIMIZE) {
            wf::get_core().default_wm->minimize_request(tv, true);
        } else if (kind == BTN_MAXIMIZE) {
            uint32_t next = (tv->pending_tiled_edges() == wf::TILED_EDGES_ALL)
                ? 0 : wf::TILED_EDGES_ALL;
            wf::get_core().default_wm->tile_request(tv, next);
        } else if (kind == BTN_CLOSE) {
            tv->close();
        }
    }

    void handle_pointer_enter(wf::pointf_t position) override {
        update_hover(position);
    }

    void handle_pointer_leave() override {
        if (hovered_btn != BTN_NONE) {
            hovered_btn = BTN_NONE;
            invalidate_titlebar();
        }
        if (!pointer_down) {
            wf::get_core().set_cursor("default");
        }
    }

    void handle_pointer_motion(wf::pointf_t position, uint32_t) override {
        update_hover(position);
        if (!pointer_down || action_Dispatched) return;

        double dx = position.x - press_local.x;
        double dy = position.y - press_local.y;
        if (std::hypot(dx, dy) < 4.0) return;

        auto view = weak_view.lock();
        if (!view) return;
        wayfire_toplevel_view tv{view.get()};

        if (pressed_btn != BTN_NONE) {
            wf::pointf_t fp = to_frame(position);
            if (button_at(fp) != pressed_btn) {
                pressed_btn = BTN_NONE;
                invalidate_titlebar();
            }
            return;
        }

        action_Dispatched = true;
        pointer_down = false;
        wf::get_core().default_wm->move_request(tv);
    }

    void handle_pointer_button(const wlr_pointer_button_event& event) override {
        auto view = weak_view.lock();
        if (!view) return;
        wayfire_toplevel_view tv{view.get()};

        if (event.state == WL_POINTER_BUTTON_STATE_PRESSED) {
            wf::get_core().default_wm->focus_raise_view(tv);
        }

        if (event.button != BTN_LEFT) return;

        if (event.state == WL_POINTER_BUTTON_STATE_PRESSED) {
            wf::pointf_t cursor = wf::get_core().get_cursor_position();
            wf::pointf_t local = cursor;
            /* Walk parent chain to convert global cursor position to surface_root_node local */
            std::vector<wf::scene::node_t *> chain;
            for (wf::scene::node_t *p = parent(); p; p = p->parent()) {
                chain.push_back(p);
            }
            for (auto it = chain.rbegin(); it != chain.rend(); ++it) {
                local = (*it)->to_local(local);
            }

            press_local = local;
            pointer_down = true;
            action_Dispatched = false;

            wf::pointf_t fp = to_frame(local);
            ButtonKind btn = button_at(fp);
            if (btn != BTN_NONE) {
                pressed_btn = btn;
                hovered_btn = btn;
                invalidate_titlebar();
                return;
            }

            pressed_btn = BTN_NONE;
            uint32_t edges = resize_edges_at(fp);
            if (edges != 0) {
                action_Dispatched = true;
                pointer_down = false;
                wf::get_core().default_wm->resize_request(tv, edges);
                return;
            }

            /* Check double-click on titlebar to toggle maximize */
            if (fp.y <= margins.top) {
                double dist = std::hypot(fp.x - last_title_click_pos.x,
                    fp.y - last_title_click_pos.y);
                if (last_title_click_ms != 0 &&
                    (event.time_msec - last_title_click_ms) < 350 &&
                    dist < 8.0) {
                    last_title_click_ms = 0;
                    action_Dispatched = true;
                    pointer_down = false;
                    uint32_t next = (tv->pending_tiled_edges() == wf::TILED_EDGES_ALL)
                        ? 0 : wf::TILED_EDGES_ALL;
                    wf::get_core().default_wm->tile_request(tv, next);
                    return;
                }
                last_title_click_ms = event.time_msec;
                last_title_click_pos = fp;
            }
        } else if (event.state == WL_POINTER_BUTTON_STATE_RELEASED) {
            ButtonKind target = pressed_btn;
            pressed_btn = BTN_NONE;
            pointer_down = false;
            invalidate_titlebar();

            if (!action_Dispatched && target != BTN_NONE && hovered_btn == target) {
                trigger_button(target);
            }
            action_Dispatched = false;
        }
    }

    void handle_touch_down(uint32_t, int finger_id, wf::pointf_t position) override {
        if (finger_id != 0) return;
        auto view = weak_view.lock();
        if (!view) return;
        wayfire_toplevel_view tv{view.get()};
        wf::get_core().default_wm->focus_raise_view(tv);

        wf::pointf_t fp = to_frame(position);
        ButtonKind btn = button_at(fp);
        if (btn != BTN_NONE) {
            pressed_btn = btn;
            hovered_btn = btn;
            invalidate_titlebar();
            return;
        }
        uint32_t edges = resize_edges_at(fp);
        if (edges != 0) {
            wf::get_core().default_wm->resize_request(tv, edges);
        } else {
            wf::get_core().default_wm->move_request(tv);
        }
    }

    void handle_touch_up(uint32_t, int finger_id, wf::pointf_t lift_off_position) override {
        if (finger_id != 0) return;
        ButtonKind target = pressed_btn;
        pressed_btn = BTN_NONE;
        hovered_btn = BTN_NONE;
        invalidate_titlebar();
        if (target != BTN_NONE && button_at(to_frame(lift_off_position)) == target) {
            trigger_button(target);
        }
    }

    void render_titlebar_texture(float scale) {
        scale = std::max(1.0f, scale);
        int tex_w = std::max(1, (int)std::round(outer_size.width * scale));
        int tex_h = std::max(1, (int)std::round(margins.top * scale));

        cairo_surface_t *surface = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, tex_w, tex_h);
        cairo_t *cr = cairo_create(surface);
        cairo_scale(cr, scale, scale);

        auto view = weak_view.lock();
        bool active = view ? view->activated : false;
        bool maximized = view ? (view->pending_tiled_edges() == wf::TILED_EDGES_ALL) : false;

        wf::color_t bg = active ? (wf::color_t)opts->active_color : (wf::color_t)opts->inactive_color;
        wf::color_t fg = (wf::color_t)opts->font_color;
        wf::color_t bd = (wf::color_t)opts->border_color;

        /* Solid flat titlebar background */
        cairo_set_operator(cr, CAIRO_OPERATOR_SOURCE);
        cairo_set_source_rgba(cr, bg.r, bg.g, bg.b, 1.0);
        cairo_paint(cr);
        cairo_set_operator(cr, CAIRO_OPERATOR_OVER);

        const double w = outer_size.width;
        const double h = margins.top;
        const double b = margins.left; /* outer border thickness when windowed */

        /* Outer top/left/right border & bottom 1px separator line */
        cairo_set_source_rgba(cr, bd.r, bd.g, bd.b, bd.a);
        if (b > 0.0) {
            cairo_rectangle(cr, 0.0, 0.0, w, b);
            cairo_rectangle(cr, 0.0, 0.0, b, h);
            cairo_rectangle(cr, w - b, 0.0, b, h);
            cairo_fill(cr);
        }
        cairo_rectangle(cr, 0.0, std::max(0.0, h - 1.0), w, 1.0);
        cairo_fill(cr);

        /* Determine available width for left-aligned title text */
        double buttons_left = w - 12.0;
        for (const auto& btn : buttons) {
            buttons_left = std::min(buttons_left, btn.box.x - 10.0);
        }
        const double title_x = b + 12.0;
        const double title_max_w = std::max(0.0, buttons_left - title_x);

        std::string title = view ? view->get_title() : "";
        if (!title.empty() && title_max_w > 16.0) {
            PangoLayout *layout = pango_cairo_create_layout(cr);
            std::string font_str = (std::string)opts->font;
            if (font_str.empty()) font_str = "Adwaita Sans";
            PangoFontDescription *desc = pango_font_description_new();
            pango_font_description_set_family(desc, font_str.c_str());
            pango_font_description_set_weight(desc, PANGO_WEIGHT_SEMIBOLD);
            pango_font_description_set_absolute_size(desc,
                std::max(9, (int)opts->font_size) * PANGO_SCALE);

            pango_layout_set_font_description(layout, desc);
            pango_layout_set_ellipsize(layout, PANGO_ELLIPSIZE_END);
            pango_layout_set_single_paragraph_mode(layout, TRUE);
            pango_layout_set_width(layout, (int)(title_max_w * PANGO_SCALE));
            pango_layout_set_text(layout, title.c_str(), (int)title.size());

            int tw = 0, th = 0;
            pango_layout_get_pixel_size(layout, &tw, &th);
            double ty = b + ((h - b) - th) * 0.5;

            double text_alpha = active ? 0.96 : 0.62;
            cairo_set_source_rgba(cr, fg.r, fg.g, fg.b, fg.a * text_alpha);
            cairo_move_to(cr, title_x, std::round(ty));
            pango_cairo_show_layout(cr, layout);

            pango_font_description_free(desc);
            g_object_unref(layout);
        }

        /* Flat rectangular Plume window control buttons */
        const double bg_lum = 0.2126 * bg.r + 0.7152 * bg.g + 0.0722 * bg.b;
        const bool light_bar = bg_lum >= 0.5;

        for (const auto& btn : buttons) {
            const bool is_hover = (hovered_btn == btn.kind);
            const bool is_press = (pressed_btn == btn.kind && is_hover);

            wf::color_t icon_col = fg;
            double icon_alpha = active ? 0.88 : 0.55;

            if (is_hover || is_press) {
                rounded_rect(cr, btn.box.x, btn.box.y, btn.box.width, btn.box.height, 5.0);
                if (btn.kind == BTN_CLOSE) {
                    if (is_press) cairo_set_source_rgba(cr, 0.773, 0.235, 0.176, 1.0);
                    else cairo_set_source_rgba(cr, 0.878, 0.310, 0.243, 1.0); /* #e04f3e */
                    cairo_fill(cr);
                    icon_col = {1.0, 1.0, 1.0, 1.0};
                    icon_alpha = 1.0;
                } else {
                    double fill_a = is_press ? (light_bar ? 0.14 : 0.16)
                                             : (light_bar ? 0.08 : 0.10);
                    double stroke_a = light_bar ? 0.14 : 0.16;
                    double c = light_bar ? 0.0 : 1.0;
                    cairo_set_source_rgba(cr, c, c, c, fill_a);
                    cairo_fill_preserve(cr);
                    cairo_set_line_width(cr, 1.0);
                    cairo_set_source_rgba(cr, c, c, c, stroke_a);
                    cairo_stroke(cr);
                    icon_alpha = 1.0;
                }
            }

            /* Crisp geometric vector glyphs (minimize line, maximize square, close cross) */
            const double cx = std::round(btn.box.x + btn.box.width * 0.5);
            const double cy = std::round(btn.box.y + btn.box.height * 0.5);

            cairo_set_source_rgba(cr, icon_col.r, icon_col.g, icon_col.b, icon_col.a * icon_alpha);
            cairo_set_line_width(cr, 1.4);
            cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
            cairo_set_line_join(cr, CAIRO_LINE_JOIN_MITER);

            if (btn.kind == BTN_MINIMIZE) {
                cairo_move_to(cr, cx - 5.0, cy + 0.5);
                cairo_line_to(cr, cx + 5.0, cy + 0.5);
                cairo_stroke(cr);
            } else if (btn.kind == BTN_MAXIMIZE) {
                if (!maximized) {
                    cairo_rectangle(cr, cx - 4.5, cy - 4.5, 9.0, 9.0);
                    cairo_stroke(cr);
                } else {
                    cairo_rectangle(cr, cx - 4.5, cy - 2.5, 7.0, 7.0);
                    cairo_stroke(cr);
                    cairo_move_to(cr, cx - 2.5, cy - 2.5);
                    cairo_line_to(cr, cx - 2.5, cy - 4.5);
                    cairo_line_to(cr, cx + 4.5, cy - 4.5);
                    cairo_line_to(cr, cx + 4.5, cy + 2.5);
                    cairo_line_to(cr, cx + 2.5, cy + 2.5);
                    cairo_stroke(cr);
                }
            } else if (btn.kind == BTN_CLOSE) {
                cairo_move_to(cr, cx - 4.5, cy - 4.5);
                cairo_line_to(cr, cx + 4.5, cy + 4.5);
                cairo_move_to(cr, cx + 4.5, cy - 4.5);
                cairo_line_to(cr, cx - 4.5, cy + 4.5);
                cairo_stroke(cr);
            }
        }

        cairo_surface_flush(surface);
        title_tex = wf::owned_texture_t{surface};
        cairo_destroy(cr);
        cairo_surface_destroy(surface);

        cached_scale = scale;
        tex_dirty = false;
    }

    class RenderInstance : public wf::scene::render_instance_t {
        std::shared_ptr<PlumeDecorationNode> self;
        wf::scene::damage_callback push_damage;
        wf::signal::connection_t<wf::scene::node_damage_signal> on_damage;

      public:
        RenderInstance(PlumeDecorationNode *node, wf::scene::damage_callback damage_cb)
            : self(std::dynamic_pointer_cast<PlumeDecorationNode>(node->shared_from_this())),
              push_damage(std::move(damage_cb)) {
            on_damage = [this] (wf::scene::node_damage_signal *ev) {
                push_damage(ev->region);
            };
            node->connect(&on_damage);
        }

        void schedule_instructions(std::vector<wf::scene::render_instruction_t>& instructions,
            const wf::render_target_t& target, wf::regionf_t& damage) override {
            if (self->outer_size.width <= 0 || self->outer_size.height <= 0) return;
            if (self->margins.top <= 0 && self->margins.left <= 0 &&
                self->margins.right <= 0 && self->margins.bottom <= 0) {
                return;
            }
            wf::geometry_t bbox = self->get_bounding_box();
            wf::regionf_t our_damage = damage & bbox;
            if (!our_damage.empty()) {
                instructions.push_back(wf::scene::render_instruction_t{
                    .instance = this,
                    .target = target,
                    .damage = std::move(our_damage),
                });
            }
        }

        void render(const wf::scene::render_instruction_t& data) override {
            const double x0 = -self->margins.left;
            const double y0 = -self->margins.top;
            const double w = self->outer_size.width;
            const double h = self->outer_size.height;

            if (self->margins.top > 0) {
                if (self->tex_dirty || !self->title_tex.get_texture() ||
                    std::fabs(self->cached_scale - data.target.scale) > 0.01f) {
                    self->render_titlebar_texture(data.target.scale);
                }
                if (auto tex = self->title_tex.get_texture()) {
                    wf::geometry_t bar_box{x0, y0, w, self->margins.top};
                    data.pass->add_texture(tex, data.target, bar_box, data.damage);
                }
            }

            wf::color_t bd = (wf::color_t)self->opts->border_color;
            const double side_h = std::max(0.0, h - self->margins.top - self->margins.bottom);
            if (self->margins.left > 0 && side_h > 0) {
                data.pass->add_rect(bd, data.target,
                    {x0, 0.0, self->margins.left, side_h}, data.damage);
            }
            if (self->margins.right > 0 && side_h > 0) {
                data.pass->add_rect(bd, data.target,
                    {x0 + w - self->margins.right, 0.0, self->margins.right, side_h},
                    data.damage);
            }
            if (self->margins.bottom > 0) {
                data.pass->add_rect(bd, data.target,
                    {x0, y0 + h - self->margins.bottom, w, self->margins.bottom},
                    data.damage);
            }
        }
    };

    void gen_render_instances(std::vector<wf::scene::render_instance_uptr>& instances,
        wf::scene::damage_callback push_damage, wf::output_t *) override {
        instances.push_back(std::make_unique<RenderInstance>(this, std::move(push_damage)));
    }
};

struct ViewDecoratorData : public wf::custom_data_t {
    std::shared_ptr<PlumeDecorationNode> node;

    ViewDecoratorData(wayfire_toplevel_view view, DecorOptions *opts) {
        node = std::make_shared<PlumeDecorationNode>(view, opts);
        wf::scene::add_back(view->get_surface_root_node(), node);
        node->sync_from_view();
    }

    ~ViewDecoratorData() override {
        if (node) {
            wf::scene::remove_child(node);
        }
    }
};

static const std::string DATA_KEY = "plume-flat-decorator";

static std::string short_layout_code(const std::string& name) {
    std::string lower = name;
    for (char& ch : lower) ch = (char)std::tolower((unsigned char)ch);
    if (lower.find("english") != std::string::npos || lower == "us" || lower == "gb") return "EN";
    if (lower.find("russian") != std::string::npos || lower == "ru") return "RU";
    if (lower.find("ukrainian") != std::string::npos || lower == "ua" || lower == "uk") return "UK";
    if (lower.find("german") != std::string::npos || lower == "de") return "DE";
    if (lower.find("french") != std::string::npos || lower == "fr") return "FR";
    if (lower.find("spanish") != std::string::npos || lower == "es") return "ES";
    if (lower.find("italian") != std::string::npos || lower == "it") return "IT";
    if (lower.find("polish") != std::string::npos || lower == "pl") return "PL";
    if (lower.find("belarus") != std::string::npos || lower == "by") return "BE";
    if (lower.find("kazakh") != std::string::npos || lower == "kz") return "KK";
    std::string code;
    for (char ch : name) {
        if (std::isalpha((unsigned char)ch)) {
            code.push_back((char)std::toupper((unsigned char)ch));
            if (code.size() == 2) break;
        }
    }
    return code.empty() ? "??" : code;
}

class PlumeDecorPlugin : public wf::plugin_interface_t {
    DecorOptions opts;
    wf::view_matcher_t ignore_views{"plumedecor/ignore_views"};
    wf::view_matcher_t forced_views{"plumedecor/forced_views"};

    wf::shared_data::ref_ptr_t<wf::ipc::method_repository_t> ipc_repo;
    wf::wl_timer<true> kbd_timer;
    int last_kbd_group = -1;
    int last_caps_state = -1;

    wf::signal::connection_t<wf::txn::new_transaction_signal> on_new_tx;
    wf::signal::connection_t<wf::view_decoration_state_updated_signal> on_deco_state;
    wf::signal::connection_t<wf::view_tiled_signal> on_view_tiled;

    struct KbdInfo {
        uint32_t group = 0;
        uint32_t count = 1;
        std::string name = "English (US)";
        std::string code = "EN";
        bool caps = false;
    };

    KbdInfo query_kbd_info() {
        KbdInfo info;
        xkb_state *state = wf::get_core().seat ? wf::get_core().seat->get_xkb_state() : nullptr;
        wlr_keyboard *kbd = (wf::get_core().seat && wf::get_core().seat->seat)
            ? wlr_seat_get_keyboard(wf::get_core().seat->seat) : nullptr;
        xkb_keymap *keymap = kbd ? kbd->keymap : (state ? xkb_state_get_keymap(state) : nullptr);
        if (keymap) {
            info.count = std::max<uint32_t>(1, xkb_keymap_num_layouts(keymap));
            if (state) {
                info.group = xkb_state_serialize_layout(state, XKB_STATE_LAYOUT_EFFECTIVE);
                info.caps = xkb_state_led_name_is_active(state, XKB_LED_NAME_CAPS) > 0;
            } else if (kbd) {
                info.group = kbd->modifiers.group;
            }
            if (info.group >= info.count) info.group = 0;
            const char *lname = xkb_keymap_layout_get_name(keymap, info.group);
            if (lname && *lname) {
                info.name = lname;
                info.code = short_layout_code(info.name);
            }
        }
        return info;
    }

    static std::string json_escape(const std::string& input) {
        std::string out;
        out.reserve(input.size() + 4);
        for (unsigned char c : input) {
            switch (c) {
                case '"': out += "\\\""; break;
                case '\\': out += "\\\\"; break;
                case '\b': out += "\\b"; break;
                case '\f': out += "\\f"; break;
                case '\n': out += "\\n"; break;
                case '\r': out += "\\r"; break;
                case '\t': out += "\\t"; break;
                default:
                    if (c < 0x20) {
                        char buf[7];
                        std::snprintf(buf, sizeof(buf), "\\u%04x", c);
                        out += buf;
                    } else {
                        out.push_back((char)c);
                    }
            }
        }
        return out;
    }

    void sync_kbd_runtime_and_signal(bool trigger_caps_osd) {
        KbdInfo info = query_kbd_info();
        const bool group_changed = ((int)info.group != last_kbd_group);
        const bool caps_changed = ((int)info.caps != last_caps_state);
        if (!group_changed && !caps_changed) return;

        if (group_changed || caps_changed) {
            last_kbd_group = (int)info.group;
            const char *rt = std::getenv("PLUME_RUNTIME");
            if (rt && *rt) {
                std::string final_path = std::string(rt) + "/kbd_layout.json";
                std::string tmp_path = final_path + ".tmp";
                std::ofstream out(tmp_path, std::ios::trunc);
                if (out) {
                    out << "{\"group\":" << info.group
                        << ",\"count\":" << info.count
                        << ",\"code\":\"" << json_escape(info.code) << "\""
                        << ",\"name\":\"" << json_escape(info.name) << "\""
                        << ",\"caps\":" << (info.caps ? "true" : "false") << "}\n";
                    out.close();
                    if (out) {
                        std::rename(tmp_path.c_str(), final_path.c_str());
                    } else {
                        std::remove(tmp_path.c_str());
                    }
                }
            }
            if (rt && *rt && last_caps_state != -1)
                wf::get_core().run("plume-services keyboard");
        }
        if (caps_changed) {
            bool first_init = (last_caps_state == -1);
            last_caps_state = (int)info.caps;
            if (!first_init && trigger_caps_osd) {
                wf::get_core().run(std::string("plume-osd caps ") + (info.caps ? "on" : "off"));
            }
        }
    }

    bool wants_decoration(wayfire_toplevel_view view) {
        if (ignore_views.matches(view)) return false;
        return view->should_be_decorated() || forced_views.matches(view);
    }

    wf::decoration_margins_t compute_margins(const wf::toplevel_state_t& state) {
        if (state.fullscreen) return {0, 0, 0, 0};
        const int th = std::max(20, (int)opts.title_height);
        const int bs = (state.tiled_edges == wf::TILED_EDGES_ALL)
            ? 0 : std::max(0, (int)opts.border_size);
        return {(double)bs, (double)bs, (double)bs, (double)(bs + th)};
    }

    void update_view_decoration(wayfire_toplevel_view view) {
        if (!view) return;
        auto toplevel = view->toplevel();
        if (!toplevel) return;

        if (wants_decoration(view)) {
            if (!toplevel->has_data(DATA_KEY)) {
                toplevel->store_data(std::make_unique<ViewDecoratorData>(view, &opts), DATA_KEY);
            }
            wf::decoration_margins_t target = compute_margins(toplevel->pending());
            if (toplevel->pending().margins.left != target.left ||
                toplevel->pending().margins.right != target.right ||
                toplevel->pending().margins.top != target.top ||
                toplevel->pending().margins.bottom != target.bottom) {
                toplevel->pending().margins = target;
                wf::get_core().tx_manager->schedule_object(toplevel);
            }
        } else if (toplevel->has_data(DATA_KEY)) {
            toplevel->erase_data(DATA_KEY);
            toplevel->pending().margins = {0, 0, 0, 0};
            wf::get_core().tx_manager->schedule_object(toplevel);
        }
    }

    void refresh_all_views(bool geometry_changed) {
        for (auto& v : wf::get_core().get_all_views()) {
            auto tv = wf::toplevel_cast(v);
            if (!tv || !tv->toplevel()) continue;
            if (geometry_changed) {
                update_view_decoration(tv);
            }
            if (tv->toplevel()->has_data(DATA_KEY)) {
                auto data = tv->toplevel()->get_data<ViewDecoratorData>(DATA_KEY);
                if (data && data->node) {
                    data->node->rebuild_buttons();
                    data->node->invalidate_titlebar();
                }
            }
        }
    }

  public:
    void init() override {
        on_new_tx = [this] (wf::txn::new_transaction_signal *ev) {
            for (const auto& obj : ev->tx->get_objects()) {
                auto toplevel = std::dynamic_pointer_cast<wf::toplevel_t>(obj);
                if (!toplevel) continue;
                auto view = wf::find_view_for_toplevel(toplevel);
                if (!view) continue;

                if (wants_decoration(view)) {
                    if (!toplevel->has_data(DATA_KEY)) {
                        toplevel->store_data(
                            std::make_unique<ViewDecoratorData>(view, &opts), DATA_KEY);
                    }
                    toplevel->pending().margins = compute_margins(toplevel->pending());
                } else {
                    if (toplevel->has_data(DATA_KEY)) {
                        toplevel->erase_data(DATA_KEY);
                    }
                    toplevel->pending().margins = {0, 0, 0, 0};
                }
            }
        };

        on_deco_state = [this] (wf::view_decoration_state_updated_signal *ev) {
            update_view_decoration(ev->view);
        };

        on_view_tiled = [this] (wf::view_tiled_signal *ev) {
            if (!ev->view || !ev->view->toplevel()) return;
            if (ev->view->toplevel()->has_data(DATA_KEY)) {
                auto data = ev->view->toplevel()->get_data<ViewDecoratorData>(DATA_KEY);
                if (data && data->node) {
                    data->node->sync_from_view();
                    data->node->invalidate_titlebar();
                }
            }
        };

        wf::get_core().tx_manager->connect(&on_new_tx);
        wf::get_core().connect(&on_deco_state);
        wf::get_core().connect(&on_view_tiled);

        auto repaint_cb = [this] () { refresh_all_views(false); };
        auto relayout_cb = [this] () { refresh_all_views(true); };

        opts.font.set_callback(repaint_cb);
        opts.font_size.set_callback(repaint_cb);
        opts.font_color.set_callback(repaint_cb);
        opts.active_color.set_callback(repaint_cb);
        opts.inactive_color.set_callback(repaint_cb);
        opts.border_color.set_callback(repaint_cb);
        opts.button_order.set_callback(repaint_cb);
        opts.title_height.set_callback(relayout_cb);
        opts.border_size.set_callback(relayout_cb);

        for (auto& v : wf::get_core().get_all_views()) {
            if (auto tv = wf::toplevel_cast(v)) {
                update_view_decoration(tv);
            }
        }

        ipc_repo->register_method("plume/get-keyboard", [this] (wf::json_t) {
            KbdInfo info = query_kbd_info();
            wf::json_t res;
            res["group"] = (int)info.group;
            res["count"] = (int)info.count;
            res["code"] = info.code;
            res["name"] = info.name;
            res["caps"] = info.caps;
            return res;
        });

        ipc_repo->register_method("plume/next-layout", [this] (wf::json_t) {
            wlr_keyboard *kbd = (wf::get_core().seat && wf::get_core().seat->seat)
                ? wlr_seat_get_keyboard(wf::get_core().seat->seat) : nullptr;
            if (kbd && kbd->keymap) {
                uint32_t count = std::max<uint32_t>(1, xkb_keymap_num_layouts(kbd->keymap));
                uint32_t next = (kbd->modifiers.group + 1) % count;
                wlr_keyboard_notify_modifiers(kbd,
                    kbd->modifiers.depressed,
                    kbd->modifiers.latched,
                    kbd->modifiers.locked,
                    next);
            }
            sync_kbd_runtime_and_signal(false);
            KbdInfo info = query_kbd_info();
            wf::json_t res;
            res["group"] = (int)info.group;
            res["code"] = info.code;
            res["name"] = info.name;
            return res;
        });

        sync_kbd_runtime_and_signal(false);
        kbd_timer.set_timeout(200, [this] () {
            sync_kbd_runtime_and_signal(true);
            return true;
        });
    }

    void fini() override {
        kbd_timer.disconnect();
        ipc_repo->unregister_method("plume/get-keyboard");
        ipc_repo->unregister_method("plume/next-layout");
        for (auto& v : wf::get_core().get_all_views()) {
            auto tv = wf::toplevel_cast(v);
            if (!tv || !tv->toplevel()) continue;
            if (tv->toplevel()->has_data(DATA_KEY)) {
                tv->toplevel()->erase_data(DATA_KEY);
                tv->toplevel()->pending().margins = {0, 0, 0, 0};
                wf::get_core().tx_manager->schedule_object(tv->toplevel());
            }
        }
    }
};

} // namespace plume_decor

DECLARE_WAYFIRE_PLUGIN(plume_decor::PlumeDecorPlugin)
