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
#include <wayfire/view-transform.hpp>
#include <wayfire/opengl.hpp>
#include <wayfire/signal-definitions.hpp>
#include <wayfire/option-wrapper.hpp>
#include <wayfire/matcher.hpp>
#include <wayfire/txn/transaction-manager.hpp>
#include <wayfire/plugins/common/cairo-util.hpp>
#include <wayfire/plugins/common/shared-core-data.hpp>
#include <wayfire/plugins/ipc/ipc-method-repository.hpp>
#include <wayfire/seat.hpp>
#include <wayfire/util.hpp>
#include <wayfire/output-layout.hpp>
#include <wayfire/render-manager.hpp>
#include "plume-anim.hpp"
extern "C" {
#include <wlr/types/wlr_seat.h>
#include <wlr/types/wlr_keyboard.h>
#include <wlr/interfaces/wlr_keyboard.h>
}

#include <linux/input-event-codes.h>
#include <xkbcommon/xkbcommon.h>
#include <cairo.h>
#include <pango/pangocairo.h>

#include <sys/stat.h>
#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdint>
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
    wf::option_wrapper_t<int> active_opacity{"plumedecor/active_opacity"};
    wf::option_wrapper_t<int> inactive_opacity{"plumedecor/inactive_opacity"};
    wf::option_wrapper_t<std::string> window_shape{"plumedecor/window_shape"};
    wf::option_wrapper_t<int> corner_radius{"plumedecor/corner_radius"};
    wf::option_wrapper_t<std::string> shape_mask{"plumedecor/shape_mask"};
    wf::option_wrapper_t<int> shape_mask_rev{"plumedecor/shape_mask_rev"};
    wf::option_wrapper_t<std::string> button_style{"plumedecor/button_style"};
    wf::option_wrapper_t<std::string> button_side{"plumedecor/button_side"};
    wf::option_wrapper_t<double> corner_power{"plumedecor/corner_power"};
    wf::option_wrapper_t<std::string> rim_style{"plumedecor/rim_style"};
    wf::option_wrapper_t<int> titlebar_alpha{"plumedecor/titlebar_alpha"};
    wf::option_wrapper_t<std::string> border_style{"plumedecor/border_style"};
};

static int parse_rim_style(const std::string& raw) {
    if (raw == "specular") return 1;
    if (raw == "hairline") return 2;
    return 0;
}

enum WindowShapeKind {
    SHAPE_SHARP = 0,
    SHAPE_ROUNDED = 1,
    SHAPE_CUSTOM = 2,
};

static WindowShapeKind parse_window_shape(const std::string& raw) {
    if (raw == "sharp") return SHAPE_SHARP;
    if (raw == "custom") return SHAPE_CUSTOM;
    return SHAPE_ROUNDED;
}

static bool is_settings_or_dialog(wayfire_toplevel_view view) {
    if (!view) return false;
    if (view->parent != nullptr) return true;
    std::string app_id = view->get_app_id();
    return app_id == "org.ouvert.plume.settings" || app_id == "plume-settings";
}

static bool point_in_rounded_rect(wf::pointf_t pt, wf::geometry_t box, double radius, double power) {
    double hw = box.width * 0.5;
    double hh = box.height * 0.5;
    double rr = std::clamp(radius, 0.0, std::min(hw, hh));
    double cx = box.x + hw;
    double cy = box.y + hh;
    double qx = std::fabs(pt.x - cx) - (hw - rr);
    double qy = std::fabs(pt.y - cy) - (hh - rr);
    double ox = std::max(qx, 0.0);
    double oy = std::max(qy, 0.0);
    double p = std::clamp(power, 1.5, 8.0);
    double corner_dist = (ox == 0.0 && oy == 0.0)
        ? 0.0
        : std::pow(std::pow(ox, p) + std::pow(oy, p), 1.0 / p);
    double dist = corner_dist + std::min(std::max(qx, qy), 0.0) - rr;
    return dist <= 0.5;
}

static const char *EFFECT_VERT_SHADER = R"(
#version 100
attribute highp vec2 position;
attribute highp vec2 uvPosition;
varying highp vec2 v_uv;
varying highp vec2 v_local;
uniform highp mat4 u_mvp;
void main() {
    gl_Position = u_mvp * vec4(position, 0.0, 1.0);
    v_local = position;
    v_uv = uvPosition;
}
)";

static const char *EFFECT_FRAG_SHADER = R"(
#version 100
@builtin_ext@
@builtin@
precision highp float;
varying highp vec2 v_uv;
varying highp vec2 v_local;
uniform highp vec4 u_box;
uniform highp float u_alpha;
uniform int u_mode;
uniform highp float u_radius;
uniform highp float u_corner_power;
uniform int u_rim_style;
uniform highp float u_is_light;
uniform highp vec4 u_border_color;
uniform sampler2D u_mask;

float superellipse_sdf(vec2 p, vec4 b, float r, float power) {
    vec2 half_size = b.zw * 0.5;
    float rr = clamp(r, 0.0, min(half_size.x, half_size.y));
    vec2 q = abs(p - (b.xy + half_size)) - (half_size - vec2(rr));
    vec2 o = max(q, vec2(0.0));
    float cdist = 0.0;
    if (o.x > 0.0 || o.y > 0.0) {
        float pp = max(power, 1.5);
        cdist = pow(pow(max(o.x, 0.0001), pp) + pow(max(o.y, 0.0001), pp), 1.0 / pp);
    }
    return cdist + min(max(q.x, q.y), 0.0) - rr;
}

void main() {
    vec4 col = get_pixel(v_uv);
    vec2 rel = (v_local - u_box.xy) / max(u_box.zw, vec2(1.0));
    float m = 1.0;
    float dist = -10.0;
    if (u_mode == 0) {
        m = step(0.0, rel.x) * step(rel.x, 1.0) * step(0.0, rel.y) * step(rel.y, 1.0);
        dist = -min(min(v_local.x - u_box.x, (u_box.x + u_box.z) - v_local.x),
                    min(v_local.y - u_box.y, (u_box.y + u_box.w) - v_local.y));
    } else if (u_mode == 1) {
        dist = superellipse_sdf(v_local, u_box, u_radius, u_corner_power);
        m = clamp(0.5 - dist, 0.0, 1.0);
    } else {
        if (rel.x < 0.0 || rel.x > 1.0 || rel.y < 0.0 || rel.y > 1.0) {
            m = 0.0;
        } else {
            m = texture2D(u_mask, rel).a;
        }
    }
    if (u_mode == 1 && u_rim_style > 0 && m > 0.004) {
        // Compute smooth outward contour normal via central differences (GLES 2.0 safe).
        float gx = superellipse_sdf(v_local + vec2(0.5, 0.0), u_box, u_radius, u_corner_power)
                 - superellipse_sdf(v_local - vec2(0.5, 0.0), u_box, u_radius, u_corner_power);
        float gy = superellipse_sdf(v_local + vec2(0.0, 0.5), u_box, u_radius, u_corner_power)
                 - superellipse_sdf(v_local - vec2(0.0, 0.5), u_box, u_radius, u_corner_power);
        vec2 n = normalize(vec2(gx, gy) + vec2(0.0001));

        // Continuous 1px anti-aliased outer contour border (replaces square Cairo top border seam).
        float border_band = smoothstep(-1.55, -0.55, dist);
        vec4 bcol_pm = vec4(u_border_color.rgb * u_border_color.a, u_border_color.a);
        col = mix(col, bcol_pm, border_band * u_border_color.a);

        // Smooth directional inner specular/hairline rim that glides continuously around curved corners.
        float inner_rim = smoothstep(-2.4, -1.25, dist) * (1.0 - smoothstep(-1.05, -0.25, dist));
        if (u_rim_style == 1) {
            float light_angle = clamp(dot(n, normalize(vec2(-0.45, -0.89))) * 0.5 + 0.5, 0.0, 1.0);
            float bottom_bounce = clamp(dot(n, normalize(vec2(0.45, 0.89))), 0.0, 1.0) * 0.25;
            float rim_strength = mix(0.26, 0.62, u_is_light) * (0.20 + 0.80 * light_angle + bottom_bounce);
            float fresnel = smoothstep(-12.0, -1.0, dist) * (1.0 - smoothstep(-1.0, 0.0, dist))
                          * 0.035 * (1.0 - u_is_light * 0.45);
            vec3 gleam = vec3(1.0) * (inner_rim * rim_strength + fresnel) * max(col.a, 0.65);
            col.rgb = clamp(col.rgb + gleam, 0.0, max(col.a, inner_rim * rim_strength));
            col.a = max(col.a, clamp(inner_rim * rim_strength * 0.5, 0.0, 1.0));
        } else if (u_rim_style == 2) {
            // Cosine roll-off from top horizontal edge through corner curve into vertical sides (no abrupt stop).
            float top_factor = clamp(-n.y, 0.0, 1.0);
            float rim_strength = mix(0.15, 0.36, u_is_light) * (0.38 + 0.62 * top_factor);
            col.rgb = clamp(col.rgb + vec3(1.0) * inner_rim * rim_strength * col.a, 0.0, col.a);
        }
    }
    gl_FragColor = col * (m * u_alpha);
}
)";

struct WindowEffectState {
    OpenGL::program_t program;
    bool program_ready = false;
    bool program_failed = false;

    GLuint mask_tex = 0;
    bool mask_dirty = true;
    std::string loaded_path;
    int loaded_rev = -1;
    time_t loaded_mtime_sec = 0;
    long loaded_mtime_nsec = 0;

    int mask_w = 0;
    int mask_h = 0;
    std::vector<uint8_t> mask_cpu;

    bool has_valid_mask() const {
        return mask_w > 0 && mask_h > 0 &&
            mask_cpu.size() == static_cast<size_t>(mask_w) * static_cast<size_t>(mask_h);
    }

    void clear_mask() {
        mask_w = 0;
        mask_h = 0;
        mask_cpu.clear();
        mask_dirty = true;
    }

    void reload_mask_if_needed(const std::string& path, int rev, bool force = false) {
        if (path.empty() || path[0] != '/') {
            if (!loaded_path.empty() || has_valid_mask() || loaded_rev != rev) {
                loaded_path.clear();
                loaded_rev = rev;
                loaded_mtime_sec = 0;
                loaded_mtime_nsec = 0;
                clear_mask();
            }
            return;
        }
        struct stat st{};
        if (stat(path.c_str(), &st) != 0 || !S_ISREG(st.st_mode) ||
            st.st_size <= 0 || st.st_size > 16L * 1024L * 1024L) {
            loaded_path = path;
            loaded_rev = rev;
            loaded_mtime_sec = 0;
            loaded_mtime_nsec = 0;
            clear_mask();
            return;
        }
        if (!force && path == loaded_path && rev == loaded_rev &&
            st.st_mtim.tv_sec == loaded_mtime_sec &&
            st.st_mtim.tv_nsec == loaded_mtime_nsec) {
            return;
        }
        loaded_path = path;
        loaded_rev = rev;
        loaded_mtime_sec = st.st_mtim.tv_sec;
        loaded_mtime_nsec = st.st_mtim.tv_nsec;

        cairo_surface_t *surf = cairo_image_surface_create_from_png(path.c_str());
        if (!surf || cairo_surface_status(surf) != CAIRO_STATUS_SUCCESS) {
            if (surf) cairo_surface_destroy(surf);
            clear_mask();
            return;
        }
        cairo_surface_flush(surf);
        int w = cairo_image_surface_get_width(surf);
        int h = cairo_image_surface_get_height(surf);
        cairo_format_t fmt = cairo_image_surface_get_format(surf);
        if (w < 16 || h < 16 || w > 2048 || h > 2048 ||
            (fmt != CAIRO_FORMAT_ARGB32 && fmt != CAIRO_FORMAT_A8)) {
            cairo_surface_destroy(surf);
            clear_mask();
            return;
        }

        const unsigned char *data = cairo_image_surface_get_data(surf);
        int stride = cairo_image_surface_get_stride(surf);
        std::vector<uint8_t> alpha(static_cast<size_t>(w) * static_cast<size_t>(h));
        size_t filled = 0;
        for (int y = 0; y < h; ++y) {
            const unsigned char *row = data + static_cast<size_t>(y) * static_cast<size_t>(stride);
            for (int x = 0; x < w; ++x) {
                uint8_t a = (fmt == CAIRO_FORMAT_A8) ? row[x] : row[x * 4 + 3];
                alpha[static_cast<size_t>(y) * static_cast<size_t>(w) + static_cast<size_t>(x)] = a;
                if (a >= 128) ++filled;
            }
        }
        cairo_surface_destroy(surf);

        /* Safety net: reject blank/nearly empty masks so windows cannot vanish. */
        if (filled * 20 < alpha.size()) {
            clear_mask();
            return;
        }
        mask_w = w;
        mask_h = h;
        mask_cpu = std::move(alpha);
        mask_dirty = true;
    }

    bool ensure_gl_resources() {
        if (program_failed) return false;
        if (!program_ready) {
            program.compile(EFFECT_VERT_SHADER, EFFECT_FRAG_SHADER);
            if (program.get_program_id(wf::TEXTURE_TYPE_RGBA) == 0) {
                program_failed = true;
                return false;
            }
            program_ready = true;
        }
        if (mask_dirty || mask_tex == 0) {
            if (mask_tex == 0) {
                GL_CALL(glGenTextures(1, &mask_tex));
            }
            GL_CALL(glBindTexture(GL_TEXTURE_2D, mask_tex));
            GL_CALL(glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR));
            GL_CALL(glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR));
            GL_CALL(glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE));
            GL_CALL(glTexParameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE));
            GL_CALL(glPixelStorei(GL_UNPACK_ALIGNMENT, 1));
            if (has_valid_mask()) {
                std::vector<uint8_t> rgba(mask_cpu.size() * 4, 255);
                for (size_t i = 0; i < mask_cpu.size(); ++i) {
                    rgba[i * 4 + 3] = mask_cpu[i];
                }
                GL_CALL(glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, mask_w, mask_h, 0,
                    GL_RGBA, GL_UNSIGNED_BYTE, rgba.data()));
            } else {
                const uint8_t white[4] = {255, 255, 255, 255};
                GL_CALL(glTexImage2D(GL_TEXTURE_2D, 0, GL_RGBA, 1, 1, 0,
                    GL_RGBA, GL_UNSIGNED_BYTE, white));
            }
            GL_CALL(glPixelStorei(GL_UNPACK_ALIGNMENT, 4));
            GL_CALL(glBindTexture(GL_TEXTURE_2D, 0));
            mask_dirty = false;
        }
        return true;
    }

    void free_gl_resources() {
        wf::gles::run_in_context_if_gles([this] () {
            if (mask_tex != 0) {
                GL_CALL(glDeleteTextures(1, &mask_tex));
                mask_tex = 0;
            }
            if (program_ready) {
                program.free_resources();
                program_ready = false;
            }
        });
        mask_dirty = true;
    }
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
    bool btn_drag_blocked = false;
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

        const std::string bstyle = (std::string)opts->button_style;
        const bool on_left = ((std::string)opts->button_side == "left");
        const double top_border = margins.left; /* 0 when maximized, border when windowed */
        const double bar_h = std::max(1.0, margins.top - top_border);

        double btn_w = 32.0;
        double btn_h = std::min(26.0, std::max(18.0, bar_h - 8.0));
        double gap = 2.0;
        double edge_pad = 5.0;
        double y = top_border + (bar_h - btn_h) * 0.5;

        if (bstyle == "traffic") {
            /* Apple HIG traffic light controls: 12pt circles, 8pt gap, leading inset. */
            btn_w = 12.0;
            btn_h = 12.0;
            gap = 8.0;
            edge_pad = (bar_h >= 36.0) ? 16.0 : 12.0;
            y = top_border + (bar_h - btn_h) * 0.5;
        } else if (bstyle == "fluent") {
            /* Windows 11 caption buttons: 46px wide, full titlebar height, flush right. */
            btn_w = 46.0;
            btn_h = bar_h;
            gap = 0.0;
            edge_pad = 0.0;
            y = top_border;
        } else if (bstyle == "material") {
            btn_w = 28.0;
            btn_h = std::min(28.0, std::max(20.0, bar_h - 8.0));
            gap = 4.0;
            edge_pad = 8.0;
            y = top_border + (bar_h - btn_h) * 0.5;
        } else if (bstyle == "oneui") {
            btn_w = 30.0;
            btn_h = std::min(30.0, std::max(20.0, bar_h - 8.0));
            gap = 6.0;
            edge_pad = 10.0;
            y = top_border + (bar_h - btn_h) * 0.5;
        } else if (bstyle == "nothing") {
            btn_w = 26.0;
            btn_h = std::min(26.0, std::max(18.0, bar_h - 10.0));
            gap = 6.0;
            edge_pad = 10.0;
            y = top_border + (bar_h - btn_h) * 0.5;
        }

        if (on_left) {
            double cursor_x = margins.left + edge_pad;
            for (const auto kind : order) {
                if (cursor_x + btn_w > outer_size.width - margins.right - 24.0) break;
                buttons.push_back({kind, {cursor_x, y, btn_w, btn_h}});
                cursor_x += btn_w + gap;
            }
        } else {
            double cursor_right = outer_size.width - (edge_pad + margins.right);
            for (auto it = order.rbegin(); it != order.rend(); ++it) {
                double x = cursor_right - btn_w;
                if (x < margins.left + 24.0) break;
                buttons.push_back({*it, {x, y, btn_w, btn_h}});
                cursor_right = x - gap;
            }
            std::reverse(buttons.begin(), buttons.end());
        }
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
        bool need_repaint = (hovered_btn != BTN_NONE || pressed_btn != BTN_NONE);
        hovered_btn = BTN_NONE;
        pressed_btn = BTN_NONE;
        pointer_down = false;
        action_Dispatched = false;
        if (need_repaint) {
            invalidate_titlebar();
        }
        wf::get_core().set_cursor("default");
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
                btn_drag_blocked = true;
                invalidate_titlebar();
            }
            return;
        }
        if (btn_drag_blocked) return;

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
            btn_drag_blocked = false;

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
            btn_drag_blocked = false;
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

    static std::string sanitize_title(std::string title) {
        title.erase(std::remove(title.begin(), title.end(), '\0'), title.end());
        constexpr size_t MAX_TITLE_BYTES = 512;
        if (title.size() > MAX_TITLE_BYTES) {
            size_t cut = MAX_TITLE_BYTES;
            while (cut > 0 && (static_cast<unsigned char>(title[cut]) & 0xC0) == 0x80) {
                --cut;
            }
            title.resize(cut);
        }
        return title;
    }

    void render_titlebar_texture(float scale) {
        scale = std::clamp(scale, 1.0f, 4.0f);
        int tex_w = std::clamp((int)std::round(outer_size.width * scale), 1, 8192);
        int tex_h = std::clamp((int)std::round(margins.top * scale), 1, 512);

        cairo_surface_t *surface = cairo_image_surface_create(CAIRO_FORMAT_ARGB32, tex_w, tex_h);
        if (!surface || cairo_surface_status(surface) != CAIRO_STATUS_SUCCESS) {
            if (surface) cairo_surface_destroy(surface);
            tex_dirty = false;
            return;
        }
        cairo_t *cr = cairo_create(surface);
        if (!cr || cairo_status(cr) != CAIRO_STATUS_SUCCESS) {
            if (cr) cairo_destroy(cr);
            cairo_surface_destroy(surface);
            tex_dirty = false;
            return;
        }
        cairo_scale(cr, scale, scale);

        auto view = weak_view.lock();
        bool active = view ? view->activated : false;
        bool maximized = view ? (view->pending_tiled_edges() == wf::TILED_EDGES_ALL) : false;

        wf::color_t bg = active ? (wf::color_t)opts->active_color : (wf::color_t)opts->inactive_color;
        wf::color_t fg = (wf::color_t)opts->font_color;
        wf::color_t bd = (wf::color_t)opts->border_color;
        const std::string bstyle = (std::string)opts->button_style;
        const std::string sep_style = (std::string)opts->border_style;
        const bool on_left = ((std::string)opts->button_side == "left");
        const double bar_alpha = std::clamp((int)opts->titlebar_alpha, 25, 100) / 100.0;

        /* Titlebar background (supports translucent alpha for compositor blur). */
        cairo_set_operator(cr, CAIRO_OPERATOR_SOURCE);
        cairo_set_source_rgba(cr, bg.r, bg.g, bg.b, bar_alpha);
        cairo_paint(cr);
        cairo_set_operator(cr, CAIRO_OPERATOR_OVER);

        const double bg_lum = 0.2126 * bg.r + 0.7152 * bg.g + 0.0722 * bg.b;
        const bool light_bar = bg_lum >= 0.5;

        const double w = outer_size.width;
        const double h = margins.top;
        const double b = margins.left; /* outer border thickness when windowed */

        if (bstyle == "traffic") {
            cairo_pattern_t *sheen = cairo_pattern_create_linear(0.0, 0.0, 0.0, std::max(1.0, h));
            cairo_pattern_add_color_stop_rgba(sheen, 0.0, 1.0, 1.0, 1.0, light_bar ? 0.16 : 0.045);
            cairo_pattern_add_color_stop_rgba(sheen, 1.0, 1.0, 1.0, 1.0, 0.0);
            cairo_set_source(cr, sheen);
            cairo_paint(cr);
            cairo_pattern_destroy(sheen);
        }

        const bool shader_rim = !maximized
            && !(view && view->pending_fullscreen())
            && parse_window_shape(opts->window_shape) == SHAPE_ROUNDED
            && (int)opts->corner_radius > 0
            && parse_rim_style(opts->rim_style) > 0
            && wf::get_core().is_gles2();

        /* Outer top/left/right border & bottom separator line */
        cairo_set_source_rgba(cr, bd.r, bd.g, bd.b, bd.a);
        if (b > 0.0 && !shader_rim) {
            cairo_rectangle(cr, 0.0, 0.0, w, b);
            cairo_rectangle(cr, 0.0, 0.0, b, h);
            cairo_rectangle(cr, w - b, 0.0, b, h);
            cairo_fill(cr);
        }
        if (sep_style == "dashed") {
            const double dashes[2] = {3.0, 3.0};
            cairo_set_dash(cr, dashes, 2, 0.0);
            cairo_set_line_width(cr, 1.0);
            cairo_move_to(cr, b, std::max(0.5, h - 0.5));
            cairo_line_to(cr, w - b, std::max(0.5, h - 0.5));
            cairo_stroke(cr);
            cairo_set_dash(cr, nullptr, 0, 0.0);
        } else if (sep_style != "none") {
            if (bstyle == "traffic") {
                double sep_c = light_bar ? 0.0 : 1.0;
                double sep_a = light_bar ? 0.08 : 0.10;
                cairo_set_source_rgba(cr, sep_c, sep_c, sep_c, sep_a);
            }
            cairo_rectangle(cr, 0.0, std::max(0.0, h - 1.0), w, 1.0);
            cairo_fill(cr);
        }

        /* Determine available horizontal range for window title text */
        double min_title_x = b + 12.0;
        double max_title_x = w - b - 12.0;
        for (const auto& btn : buttons) {
            if (on_left) {
                min_title_x = std::max(min_title_x, btn.box.x + btn.box.width + 14.0);
            } else {
                max_title_x = std::min(max_title_x, btn.box.x - 10.0);
            }
        }
        const double title_max_w = std::max(0.0, max_title_x - min_title_x);

        std::string title = view ? sanitize_title(view->get_title()) : "";
        if (!title.empty() && title_max_w > 16.0) {
            PangoLayout *layout = pango_cairo_create_layout(cr);
            std::string font_str = (std::string)opts->font;
            if (font_str.empty()) font_str = "Adwaita Sans";
            PangoFontDescription *desc = pango_font_description_new();
            pango_font_description_set_family(desc, font_str.c_str());
            pango_font_description_set_weight(desc,
                (bstyle == "fluent" || bstyle == "nothing") ? PANGO_WEIGHT_NORMAL : PANGO_WEIGHT_SEMIBOLD);
            int eff_font_px = (bstyle == "fluent")
                ? std::max(9, (int)opts->font_size - 2)
                : (bstyle == "traffic")
                    ? std::max(9, (int)opts->font_size - 1)
                    : std::max(9, (int)opts->font_size);
            pango_font_description_set_absolute_size(desc, eff_font_px * PANGO_SCALE);

            pango_layout_set_font_description(layout, desc);
            pango_layout_set_ellipsize(layout, PANGO_ELLIPSIZE_END);
            pango_layout_set_single_paragraph_mode(layout, TRUE);
            pango_layout_set_width(layout, (int)(title_max_w * PANGO_SCALE));
            pango_layout_set_text(layout, title.c_str(), (int)title.size());

            int tw = 0, th = 0;
            pango_layout_get_pixel_size(layout, &tw, &th);
            double tx = min_title_x;
            if (on_left) {
                /* Center window title cleanly in macOS-style titlebars while avoiding controls. */
                double centered = (w - tw) * 0.5;
                tx = std::clamp(centered, min_title_x, std::max(min_title_x, max_title_x - tw));
            }
            double ty = b + ((h - b) - th) * 0.5;

            double text_alpha = active ? 0.96 : 0.55;
            cairo_set_source_rgba(cr, fg.r, fg.g, fg.b, fg.a * text_alpha);
            cairo_move_to(cr, std::round(tx), std::round(ty));
            pango_cairo_show_layout(cr, layout);

            pango_font_description_free(desc);
            g_object_unref(layout);
        }

        /* Window control buttons styled per active design language */
        const bool traffic_group_hover = (bstyle == "traffic" && hovered_btn != BTN_NONE);

        for (const auto& btn : buttons) {
            const bool is_hover = (hovered_btn == btn.kind);
            const bool is_press = (pressed_btn == btn.kind && is_hover);
            const double cx = std::round(btn.box.x + btn.box.width * 0.5);
            const double cy = std::round(btn.box.y + btn.box.height * 0.5);

            if (bstyle == "traffic") {
                double cr_r = btn.box.width * 0.5;
                double dim = is_press ? 0.80 : 1.0;
                double stroke_r = 0.0, stroke_g = 0.0, stroke_b = 0.0;
                double stroke_a = light_bar ? 0.10 : 0.08;
                cairo_arc(cr, btn.box.x + cr_r, btn.box.y + cr_r, cr_r, 0.0, 2.0 * 3.14159265358979323846);
                if (!active && !traffic_group_hover) {
                    if (light_bar) {
                        cairo_set_source_rgba(cr, 0.81, 0.81, 0.83, 1.0);
                    } else {
                        cairo_set_source_rgba(cr, 0.32, 0.32, 0.34, 1.0);
                        stroke_r = 1.0; stroke_g = 1.0; stroke_b = 1.0;
                    }
                } else if (btn.kind == BTN_CLOSE) {
                    cairo_set_source_rgba(cr, 1.000 * dim, 0.373 * dim, 0.341 * dim, 1.0); /* #FF5F57 */
                    if (light_bar) { stroke_r = 0.878; stroke_g = 0.267; stroke_b = 0.243; stroke_a = 1.0; } /* #E0443E */
                    else { stroke_a = 0.32; }
                } else if (btn.kind == BTN_MINIMIZE) {
                    cairo_set_source_rgba(cr, 0.996 * dim, 0.737 * dim, 0.180 * dim, 1.0); /* #FEBC2E */
                    if (light_bar) { stroke_r = 0.871; stroke_g = 0.631; stroke_b = 0.137; stroke_a = 1.0; } /* #DEA123 */
                    else { stroke_a = 0.32; }
                } else {
                    cairo_set_source_rgba(cr, 0.157 * dim, 0.784 * dim, 0.251 * dim, 1.0); /* #28C840 */
                    if (light_bar) { stroke_r = 0.102; stroke_g = 0.671; stroke_b = 0.161; stroke_a = 1.0; } /* #1AAB29 */
                    else { stroke_a = 0.32; }
                }
                cairo_fill_preserve(cr);
                cairo_set_line_width(cr, 0.6);
                cairo_set_source_rgba(cr, stroke_r, stroke_g, stroke_b, stroke_a);
                cairo_stroke(cr);

                if (traffic_group_hover) {
                    double gx = btn.box.x + cr_r;
                    double gy = btn.box.y + cr_r;
                    cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
                    if (btn.kind == BTN_CLOSE) {
                        cairo_set_line_width(cr, 1.25);
                        cairo_set_source_rgba(cr, 0.302, 0.000, 0.000, 0.80);
                        cairo_move_to(cr, gx - 2.4, gy - 2.4);
                        cairo_line_to(cr, gx + 2.4, gy + 2.4);
                        cairo_move_to(cr, gx + 2.4, gy - 2.4);
                        cairo_line_to(cr, gx - 2.4, gy + 2.4);
                        cairo_stroke(cr);
                    } else if (btn.kind == BTN_MINIMIZE) {
                        cairo_set_line_width(cr, 1.25);
                        cairo_set_source_rgba(cr, 0.600, 0.341, 0.000, 0.82);
                        cairo_move_to(cr, gx - 2.9, gy);
                        cairo_line_to(cr, gx + 2.9, gy);
                        cairo_stroke(cr);
                    } else if (btn.kind == BTN_MAXIMIZE) {
                        /* Modern macOS opposing diagonal corner triangles. */
                        cairo_set_source_rgba(cr, 0.000, 0.396, 0.000, 0.82);
                        cairo_move_to(cr, gx - 2.8, gy - 2.8);
                        cairo_line_to(cr, gx + 0.7, gy - 2.8);
                        cairo_line_to(cr, gx - 2.8, gy + 0.7);
                        cairo_close_path(cr);
                        cairo_fill(cr);
                        cairo_move_to(cr, gx + 2.8, gy + 2.8);
                        cairo_line_to(cr, gx - 0.7, gy + 2.8);
                        cairo_line_to(cr, gx + 2.8, gy - 0.7);
                        cairo_close_path(cr);
                        cairo_fill(cr);
                    }
                }
                continue;
            }

            wf::color_t icon_col = fg;
            double icon_alpha = active ? 0.88 : 0.50;

            if (bstyle == "fluent") {
                if (is_hover || is_press) {
                    cairo_rectangle(cr, btn.box.x, btn.box.y, btn.box.width, btn.box.height);
                    if (btn.kind == BTN_CLOSE) {
                        if (is_press) cairo_set_source_rgba(cr, 0.706, 0.184, 0.133, 1.0);
                        else cairo_set_source_rgba(cr, 0.769, 0.169, 0.110, 1.0); /* #C42B1C */
                        cairo_fill(cr);
                        icon_col = {1.0, 1.0, 1.0, 1.0};
                    } else {
                        double c = light_bar ? 0.0 : 1.0;
                        double a = is_press ? (light_bar ? 0.10 : 0.12) : (light_bar ? 0.06 : 0.08);
                        cairo_set_source_rgba(cr, c, c, c, a);
                        cairo_fill(cr);
                    }
                    icon_alpha = 1.0;
                }
                cairo_set_source_rgba(cr, icon_col.r, icon_col.g, icon_col.b, icon_col.a * icon_alpha);
                cairo_set_line_width(cr, 1.0);
                cairo_set_line_cap(cr, CAIRO_LINE_CAP_SQUARE);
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
                continue;
            }

            const bool is_circle = (bstyle == "material" || bstyle == "oneui" || bstyle == "nothing");
            const double btn_rad = is_circle ? (btn.box.height * 0.5) : 5.0;

            if (bstyle == "nothing") {
                rounded_rect(cr, btn.box.x + 0.5, btn.box.y + 0.5, btn.box.width - 1.0, btn.box.height - 1.0, btn_rad);
                if (is_hover || is_press) {
                    if (btn.kind == BTN_CLOSE) {
                        cairo_set_source_rgba(cr, 0.843, 0.098, 0.129, is_press ? 0.86 : 1.0); /* #D71921 */
                        cairo_fill(cr);
                        icon_col = {1.0, 1.0, 1.0, 1.0};
                    } else {
                        cairo_set_source_rgba(cr, fg.r, fg.g, fg.b, is_press ? 0.86 : 1.0);
                        cairo_fill(cr);
                        icon_col = {bg.r, bg.g, bg.b, 1.0};
                    }
                    icon_alpha = 1.0;
                } else {
                    cairo_set_line_width(cr, 1.0);
                    cairo_set_source_rgba(cr, bd.r, bd.g, bd.b, active ? 1.0 : 0.65);
                    cairo_stroke(cr);
                }
            } else if (is_hover || is_press) {
                rounded_rect(cr, btn.box.x, btn.box.y, btn.box.width, btn.box.height, btn_rad);
                if (btn.kind == BTN_CLOSE) {
                    if (is_press) cairo_set_source_rgba(cr, 0.773, 0.235, 0.176, 1.0);
                    else cairo_set_source_rgba(cr, 0.878, 0.310, 0.243, 1.0); /* #e04f3e */
                    cairo_fill(cr);
                    icon_col = {1.0, 1.0, 1.0, 1.0};
                    icon_alpha = 1.0;
                } else {
                    double fill_a = is_press ? (light_bar ? 0.14 : 0.16)
                                             : (light_bar ? 0.08 : 0.10);
                    double c = light_bar ? 0.0 : 1.0;
                    cairo_set_source_rgba(cr, c, c, c, fill_a);
                    if (is_circle) {
                        cairo_fill(cr);
                    } else {
                        cairo_fill_preserve(cr);
                        cairo_set_line_width(cr, 1.0);
                        cairo_set_source_rgba(cr, c, c, c, light_bar ? 0.14 : 0.16);
                        cairo_stroke(cr);
                    }
                    icon_alpha = 1.0;
                }
            }

            cairo_set_source_rgba(cr, icon_col.r, icon_col.g, icon_col.b, icon_col.a * icon_alpha);
            cairo_set_line_width(cr, (bstyle == "oneui") ? 1.6 : 1.4);
            cairo_set_line_cap(cr, CAIRO_LINE_CAP_ROUND);
            cairo_set_line_join(cr, is_circle ? CAIRO_LINE_JOIN_ROUND : CAIRO_LINE_JOIN_MITER);

            if (btn.kind == BTN_MINIMIZE) {
                cairo_move_to(cr, cx - 4.5, cy + 0.5);
                cairo_line_to(cr, cx + 4.5, cy + 0.5);
                cairo_stroke(cr);
            } else if (btn.kind == BTN_MAXIMIZE) {
                if (!maximized) {
                    if (is_circle) rounded_rect(cr, cx - 4.2, cy - 4.2, 8.4, 8.4, 1.8);
                    else cairo_rectangle(cr, cx - 4.5, cy - 4.5, 9.0, 9.0);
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
                cairo_move_to(cr, cx - 4.2, cy - 4.2);
                cairo_line_to(cr, cx + 4.2, cy + 4.2);
                cairo_move_to(cr, cx + 4.2, cy - 4.2);
                cairo_line_to(cr, cx - 4.2, cy + 4.2);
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
        sync_from_view();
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
static const std::string EFFECT_DATA_KEY = "plume-window-effect";

class PlumeWindowEffectNode : public wf::scene::transformer_base_node_t {
  public:
    std::weak_ptr<wf::toplevel_view_interface_t> weak_view;
    DecorOptions *opts;
    WindowEffectState *fx;

    PlumeWindowEffectNode(wayfire_toplevel_view view, DecorOptions *options,
        WindowEffectState *state)
        : transformer_base_node_t(false), weak_view(view->weak_from_this()),
          opts(options), fx(state) {}

    std::string stringify() const override {
        return "plume-window-effect";
    }

    float effective_opacity(wayfire_toplevel_view view) const {
        if (view->pending_fullscreen()) return 1.0f;
        int pct = view->activated ? (int)opts->active_opacity : (int)opts->inactive_opacity;
        return std::clamp(pct, 20, 100) / 100.0f;
    }

    WindowShapeKind effective_shape(wayfire_toplevel_view view) const {
        if (view->pending_fullscreen() || view->pending_tiled_edges() == wf::TILED_EDGES_ALL) {
            return SHAPE_SHARP;
        }
        WindowShapeKind mode = parse_window_shape(opts->window_shape);
        if (mode == SHAPE_CUSTOM) {
            if (!is_settings_or_dialog(view) && fx->has_valid_mask()) {
                return SHAPE_CUSTOM;
            }
            mode = SHAPE_ROUNDED;
        }
        if (mode == SHAPE_ROUNDED && (int)opts->corner_radius <= 0) {
            return SHAPE_SHARP;
        }
        return mode;
    }

    wf::geometry_t shape_box(wayfire_toplevel_view view) {
        wf::geometry_t geom = view->get_geometry();
        if (geom.width > 0 && geom.height > 0) {
            return geom;
        }
        return get_children_bounding_box();
    }

    bool point_in_mask(wayfire_toplevel_view view, const wf::pointf_t& pt) {
        WindowShapeKind mode = effective_shape(view);
        if (mode == SHAPE_SHARP) return true;
        wf::geometry_t box = shape_box(view);
        if (box.width <= 0 || box.height <= 0) return true;

        if (mode == SHAPE_ROUNDED) {
            return point_in_rounded_rect(pt, box, (double)(int)opts->corner_radius,
                (double)opts->corner_power);
        }

        double u = (pt.x - box.x) / box.width;
        double v = (pt.y - box.y) / box.height;
        if (u < 0.0 || u > 1.0 || v < 0.0 || v > 1.0) return false;
        int ix = std::clamp((int)(u * fx->mask_w), 0, fx->mask_w - 1);
        int iy = std::clamp((int)(v * fx->mask_h), 0, fx->mask_h - 1);
        return fx->mask_cpu[static_cast<size_t>(iy) * static_cast<size_t>(fx->mask_w) +
            static_cast<size_t>(ix)] >= 128;
    }

    std::optional<wf::scene::input_node_t> find_node_at(const wf::pointf_t& at) override {
        auto hit = wf::scene::floating_inner_node_t::find_node_at(at);
        if (!hit) return {};
        if (auto view = weak_view.lock()) {
            if (!point_in_mask(view, at)) {
                return {};
            }
        }
        return hit;
    }

    class RenderInstance : public wf::scene::transformer_render_instance_t<PlumeWindowEffectNode> {
      public:
        using transformer_render_instance_t<PlumeWindowEffectNode>::transformer_render_instance_t;

        void schedule_instructions(
            std::vector<wf::scene::render_instruction_t>& instructions,
            const wf::render_target_t& target, wf::regionf_t& damage) override {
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
            auto view = self->weak_view.lock();
            if (!view) return;
            auto tex = get_texture(data.target.scale);
            if (!tex) return;
            wf::geometry_t bbox = self->get_children_bounding_box();
            if (bbox.width <= 0 || bbox.height <= 0) return;

            float alpha = self->effective_opacity(view);
            WindowShapeKind mode = self->effective_shape(view);
            int rim_style = (view->pending_fullscreen() || view->pending_tiled_edges() == wf::TILED_EDGES_ALL)
                ? 0 : parse_rim_style(self->opts->rim_style);
            if (!wf::get_core().is_gles2() || (mode == SHAPE_SHARP && alpha >= 0.999f && rim_style == 0)) {
                data.pass->add_texture(tex, data.target, bbox, data.damage, alpha);
                return;
            }

            wf::geometry_t box = self->shape_box(view);
            wf::color_t bg = (wf::color_t)self->opts->active_color;
            wf::color_t bd = (wf::color_t)self->opts->border_color;
            float is_light = (0.2126 * bg.r + 0.7152 * bg.g + 0.0722 * bg.b >= 0.5) ? 1.0f : 0.0f;
            bool rendered = false;
            data.pass->custom_gles_subpass(data.target, [&] () {
                if (!self->fx->ensure_gl_resources()) {
                    return;
                }
                wf::gles_texture_t gles_tex{tex};
                auto& prog = self->fx->program;
                prog.use(gles_tex.type);
                prog.set_active_texture(gles_tex);

                GL_CALL(glActiveTexture(GL_TEXTURE1));
                GL_CALL(glBindTexture(GL_TEXTURE_2D, self->fx->mask_tex));
                prog.uniform1i("u_mask", 1);

                glm::mat4 mvp = wf::gles::render_target_orthographic_projection(data.target);
                prog.uniformMatrix4f("u_mvp", mvp);
                prog.uniform4f("u_box", glm::vec4(
                    (float)box.x, (float)box.y, (float)box.width, (float)box.height));
                prog.uniform1f("u_alpha", alpha);
                prog.uniform1i("u_mode", (int)mode);
                prog.uniform1f("u_radius", (float)std::max(0, (int)self->opts->corner_radius));
                prog.uniform1f("u_corner_power", (float)std::clamp((double)self->opts->corner_power, 1.5, 8.0));
                prog.uniform1i("u_rim_style", rim_style);
                prog.uniform1f("u_is_light", is_light);
                prog.uniform4f("u_border_color", glm::vec4(
                    (float)bd.r, (float)bd.g, (float)bd.b, (float)bd.a));

                const float x1 = (float)bbox.x;
                const float y1 = (float)bbox.y;
                const float x2 = (float)(bbox.x + bbox.width);
                const float y2 = (float)(bbox.y + bbox.height);
                const float verts[8] = {
                    x1, y1,
                    x2, y1,
                    x2, y2,
                    x1, y2,
                };
                const float uvs[8] = {
                    0.0f, 1.0f,
                    1.0f, 1.0f,
                    1.0f, 0.0f,
                    0.0f, 0.0f,
                };

                GL_CALL(glBindBuffer(GL_ARRAY_BUFFER, 0));
                prog.attrib_pointer("position", 2, 0, verts);
                prog.attrib_pointer("uvPosition", 2, 0, uvs);

                wf::gles::for_each_scissor_rect(data.target, data.damage, [&] () {
                    GL_CALL(glDrawArrays(GL_TRIANGLE_FAN, 0, 4));
                });

                GL_CALL(glActiveTexture(GL_TEXTURE1));
                GL_CALL(glBindTexture(GL_TEXTURE_2D, 0));
                GL_CALL(glActiveTexture(GL_TEXTURE0));
                GL_CALL(glBindTexture(gles_tex.target, 0));
                prog.deactivate();
                rendered = true;
            });

            if (!rendered) {
                data.pass->add_texture(tex, data.target, bbox, data.damage, alpha);
            }
        }
    };

    void gen_render_instances(std::vector<wf::scene::render_instance_uptr>& instances,
        wf::scene::damage_callback push_damage, wf::output_t *shown_on) override {
        instances.push_back(std::make_unique<RenderInstance>(this, std::move(push_damage), shown_on));
    }
};

struct ViewEffectData : public wf::custom_data_t {
    std::weak_ptr<wf::toplevel_view_interface_t> weak_view;
    std::shared_ptr<PlumeWindowEffectNode> node;

    wf::signal::connection_t<wf::view_activated_state_signal> on_activated;
    wf::signal::connection_t<wf::view_geometry_changed_signal> on_geometry;
    wf::signal::connection_t<wf::view_fullscreen_signal> on_fullscreen;
    wf::signal::connection_t<wf::view_tiled_signal> on_tiled;

    ViewEffectData(wayfire_toplevel_view view, DecorOptions *opts, WindowEffectState *fx)
        : weak_view(view->weak_from_this()) {
        node = std::make_shared<PlumeWindowEffectNode>(view, opts, fx);
        auto tr = view->get_transformed_node();
        tr->begin_transform_update();
        tr->add_transformer(node, wf::TRANSFORMER_2D - 10, EFFECT_DATA_KEY);
        tr->end_transform_update();

        auto damage_self = [this] () {
            if (auto v = weak_view.lock()) {
                v->damage();
            }
        };
        on_activated = [damage_self] (wf::view_activated_state_signal *) { damage_self(); };
        on_geometry = [damage_self] (wf::view_geometry_changed_signal *) { damage_self(); };
        on_fullscreen = [damage_self] (wf::view_fullscreen_signal *) { damage_self(); };
        on_tiled = [damage_self] (wf::view_tiled_signal *) { damage_self(); };

        view->connect(&on_activated);
        view->connect(&on_geometry);
        view->connect(&on_fullscreen);
        view->connect(&on_tiled);
    }

    ~ViewEffectData() override {
        if (auto view = weak_view.lock()) {
            auto tr = view->get_transformed_node();
            tr->begin_transform_update();
            tr->rem_transformer(node);
            tr->end_transform_update();
        }
        node.reset();
    }
};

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
    plume_anim::AppleWindowZoom apple_zoom;
    WindowEffectState fx;
    wf::view_matcher_t ignore_views{"plumedecor/ignore_views"};
    wf::view_matcher_t forced_views{"plumedecor/forced_views"};

    wf::shared_data::ref_ptr_t<wf::ipc::method_repository_t> ipc_repo;
    wf::wl_timer<true> kbd_timer;
    int last_kbd_group = -1;
    int last_caps_state = -1;
    std::string last_kbd_code;
    std::string last_kbd_name;

    wf::signal::connection_t<wf::txn::new_transaction_signal> on_new_tx;
    wf::signal::connection_t<wf::view_decoration_state_updated_signal> on_deco_state;
    wf::signal::connection_t<wf::view_tiled_signal> on_view_tiled;
    wf::signal::connection_t<wf::view_mapped_signal> on_view_mapped;
    wf::signal::connection_t<wf::view_unmapped_signal> on_view_unmapped;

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
        const bool group_changed = ((int)info.group != last_kbd_group)
            || (info.code != last_kbd_code)
            || (info.name != last_kbd_name);
        const bool caps_changed = ((int)info.caps != last_caps_state);
        if (!group_changed && !caps_changed) return;

        if (group_changed || caps_changed) {
            last_kbd_group = (int)info.group;
            last_kbd_code = info.code;
            last_kbd_name = info.name;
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

    bool view_needs_effect(wayfire_toplevel_view view) const {
        if (!view || view->role != wf::VIEW_ROLE_TOPLEVEL || !view->toplevel()) return false;
        if (view->pending_fullscreen()) return false;
        if (std::clamp((int)opts.active_opacity, 20, 100) < 100) return true;
        if (std::clamp((int)opts.inactive_opacity, 20, 100) < 100) return true;
        if (view->pending_tiled_edges() == wf::TILED_EDGES_ALL) return false;
        WindowShapeKind mode = parse_window_shape(opts.window_shape);
        if (mode == SHAPE_CUSTOM) {
            if (!is_settings_or_dialog(view) && fx.has_valid_mask()) {
                return true;
            }
            mode = SHAPE_ROUNDED;
        }
        if (mode == SHAPE_ROUNDED && (int)opts.corner_radius > 0) {
            return true;
        }
        if (parse_rim_style(opts.rim_style) != 0) {
            return true;
        }
        return false;
    }

    void update_view_effect(wayfire_toplevel_view view) {
        if (!view || !view->toplevel()) return;
        auto toplevel = view->toplevel();
        if (view_needs_effect(view)) {
            if (!toplevel->has_data(EFFECT_DATA_KEY)) {
                toplevel->store_data(
                    std::make_unique<ViewEffectData>(view, &opts, &fx), EFFECT_DATA_KEY);
            } else {
                view->damage();
            }
        } else if (toplevel->has_data(EFFECT_DATA_KEY)) {
            toplevel->erase_data(EFFECT_DATA_KEY);
            view->damage();
        }
    }

    void refresh_all_effects(bool reload_mask) {
        if (reload_mask) {
            fx.reload_mask_if_needed((std::string)opts.shape_mask, (int)opts.shape_mask_rev, true);
        }
        for (auto& v : wf::get_core().get_all_views()) {
            if (auto tv = wf::toplevel_cast(v)) {
                update_view_effect(tv);
            }
        }
        for (auto *output : wf::get_core().output_layout->get_outputs()) {
            if (output && output->render) {
                output->render->damage_whole();
            }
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
                    data->node->sync_from_view();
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
                update_view_effect(view);
            }
        };

        on_deco_state = [this] (wf::view_decoration_state_updated_signal *ev) {
            update_view_decoration(ev->view);
        };

        on_view_tiled = [this] (wf::view_tiled_signal *ev) {
            if (!ev->view || !ev->view->toplevel()) return;
            if ((std::string)opts.button_style == "traffic" &&
                (ev->old_edges == wf::TILED_EDGES_ALL || ev->new_edges == wf::TILED_EDGES_ALL)) {
                apple_zoom.track(ev->view);
            }
            if (ev->view->toplevel()->has_data(DATA_KEY)) {
                auto data = ev->view->toplevel()->get_data<ViewDecoratorData>(DATA_KEY);
                if (data && data->node) {
                    data->node->sync_from_view();
                    data->node->invalidate_titlebar();
                }
            }
            update_view_effect(ev->view);
        };

        on_view_mapped = [this] (wf::view_mapped_signal *ev) {
            if (auto tv = wf::toplevel_cast(ev->view)) {
                update_view_effect(tv);
            }
        };

        on_view_unmapped = [this] (wf::view_unmapped_signal *ev) {
            if (auto tv = wf::toplevel_cast(ev->view)) {
                if (tv->toplevel() && tv->toplevel()->has_data(EFFECT_DATA_KEY)) {
                    tv->toplevel()->erase_data(EFFECT_DATA_KEY);
                }
            }
        };

        wf::get_core().tx_manager->connect(&on_new_tx);
        wf::get_core().connect(&on_deco_state);
        wf::get_core().connect(&on_view_tiled);
        wf::get_core().connect(&on_view_mapped);
        wf::get_core().connect(&on_view_unmapped);

        auto repaint_cb = [this] () { refresh_all_views(false); };
        auto relayout_cb = [this] () { refresh_all_views(true); };
        auto effect_cb = [this] () {
            refresh_all_effects(false);
            refresh_all_views(false);
        };
        auto mask_cb = [this] () {
            refresh_all_effects(true);
            refresh_all_views(false);
        };
        auto color_cb = [this] () {
            refresh_all_views(false);
            refresh_all_effects(false);
        };

        opts.font.set_callback(repaint_cb);
        opts.font_size.set_callback(repaint_cb);
        opts.font_color.set_callback(repaint_cb);
        opts.active_color.set_callback(color_cb);
        opts.inactive_color.set_callback(repaint_cb);
        opts.border_color.set_callback(color_cb);
        opts.button_order.set_callback(repaint_cb);
        opts.button_style.set_callback(repaint_cb);
        opts.button_side.set_callback(repaint_cb);
        opts.titlebar_alpha.set_callback(repaint_cb);
        opts.border_style.set_callback(repaint_cb);
        opts.title_height.set_callback(relayout_cb);
        opts.border_size.set_callback(relayout_cb);
        opts.active_opacity.set_callback(effect_cb);
        opts.inactive_opacity.set_callback(effect_cb);
        opts.window_shape.set_callback(mask_cb);
        opts.corner_radius.set_callback(effect_cb);
        opts.corner_power.set_callback(effect_cb);
        opts.rim_style.set_callback(effect_cb);
        opts.shape_mask.set_callback(mask_cb);
        opts.shape_mask_rev.set_callback(mask_cb);

        fx.reload_mask_if_needed((std::string)opts.shape_mask, (int)opts.shape_mask_rev, true);
        for (auto& v : wf::get_core().get_all_views()) {
            if (auto tv = wf::toplevel_cast(v)) {
                update_view_decoration(tv);
                update_view_effect(tv);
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

        plume_anim::register_effects();
        sync_kbd_runtime_and_signal(false);
        kbd_timer.set_timeout(200, [this] () {
            sync_kbd_runtime_and_signal(true);
            return true;
        });
    }

    bool is_unloadable() override {
        return false;
    }

    void fini() override {
        on_new_tx.disconnect();
        on_deco_state.disconnect();
        on_view_tiled.disconnect();
        on_view_mapped.disconnect();
        on_view_unmapped.disconnect();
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
            if (tv->toplevel()->has_data(EFFECT_DATA_KEY)) {
                tv->toplevel()->erase_data(EFFECT_DATA_KEY);
            }
        }
        fx.free_gl_resources();
        plume_anim::unregister_effects();
    }
};

} // namespace plume_decor

DECLARE_WAYFIRE_PLUGIN(plume_decor::PlumeDecorPlugin)
