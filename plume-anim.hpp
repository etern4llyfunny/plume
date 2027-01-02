#pragma once
/* Custom native Wayfire window animations matching each Plume system style:
 *   plume-liquid-glass : macOS 26 Tahoe fluid spring pop + GLES2 Genie dock warp
 *   plume-sequoia      : macOS Sequoia crisp launch + tight Genie dock warp
 *   plume-m3           : Google Pixel / Material 3 Expressive damped spring overshoot
 *   plume-oneui        : Samsung One UI 7 long decelerate vertical glide
 *   plume-nothing      : Nothing OS snappy quantized mechanical reveal
 *   plume-fluent       : Microsoft Windows 11 FastInvoke launch & taskbar drop
 */

#include <wayfire/core.hpp>
#include <wayfire/opengl.hpp>
#include <wayfire/output.hpp>
#include <wayfire/output-layout.hpp>
#include <wayfire/scene-render.hpp>
#include <wayfire/toplevel-view.hpp>
#include <wayfire/view.hpp>
#include <wayfire/view-transform.hpp>
#include <wayfire/plugins/animate/animate.hpp>
#include <wayfire/plugins/crossfade.hpp>
#include <wayfire/plugins/common/shared-core-data.hpp>
#include <wayfire/util/duration.hpp>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <memory>
#include <set>
#include <string>
#include <vector>

namespace plume_anim {

static constexpr const char *ANIM_VERT_SHADER = R"(
#version 100
attribute mediump vec2 position;
attribute highp vec3 uvPosition;
varying highp vec3 v_uv;
uniform mat4 u_mvp;
void main() {
    gl_Position = u_mvp * vec4(position, 0.0, 1.0);
    v_uv = uvPosition;
}
)";

static constexpr const char *ANIM_FRAG_SHADER = R"(
#version 100
@builtin_ext@
precision mediump float;
@builtin@
varying highp vec3 v_uv;
uniform highp float u_alpha;
void main() {
    // Interpolate distance from the left edge and row width separately.
    // Dividing here keeps text straight across each strip's diagonal.
    gl_FragColor = get_pixel(vec2(v_uv.x / v_uv.z, v_uv.y)) * u_alpha;
}
)";

inline double clamp01(double v) {
    return std::clamp(v, 0.0, 1.0);
}

inline double smoothstep01(double e0, double e1, double x) {
    double t = clamp01((x - e0) / std::max(1e-6, e1 - e0));
    return t * t * (3.0 - 2.0 * t);
}

/* Grid handles geometry and interrupted resizes. Keep its old layout visible
 * only until the window picks up speed, so labels don't double as it settles. */
class AppleWindowZoom {
    using Node = wf::grid::crossfade_node_t;
    std::map<std::weak_ptr<Node>, float, std::owner_less<>> active;
    wf::signal::connection_t<wf::render_pass_begin_signal> before_render =
        [this] (wf::render_pass_begin_signal *) {
            for (auto it = active.begin(); it != active.end();) {
                if (auto node = it->first.lock()) {
                    if (std::abs(node->overlay_alpha - it->second) > 1e-5f) {
                        float mapped = (float)smoothstep01(0.20, 0.52, node->overlay_alpha);
                        node->overlay_alpha = mapped;
                        it->second = mapped;
                    }
                    ++it;
                } else {
                    it = active.erase(it);
                }
            }
            if (active.empty()) before_render.disconnect();
        };

  public:
    void track(wayfire_toplevel_view view) {
        auto node = view->get_transformed_node()->get_transformer<Node>();
        if (!node) return;
        active.emplace(node, -1.0f);
        if (!before_render.is_connected()) wf::get_core().connect(&before_render);
    }
};

/* Underdamped harmonic spring response (0 -> ~1.03 -> 1.0) normalized so f(0)=0, f(1)=1. */
inline double damped_spring(double t, double zeta, double omega) {
    t = clamp01(t);
    double wd = omega * std::sqrt(std::max(1e-4, 1.0 - zeta * zeta));
    auto raw = [=](double s) {
        double env = std::exp(-zeta * omega * s);
        return 1.0 - env * (std::cos(wd * s) + (zeta * omega / wd) * std::sin(wd * s));
    };
    double r1 = raw(1.0);
    return (std::abs(r1) > 1e-4) ? raw(t) / r1 : t;
}

inline double ease_out_cubic(double t) {
    t = clamp01(t);
    double u = 1.0 - t;
    return 1.0 - u * u * u;
}

inline double ease_in_cubic(double t) {
    t = clamp01(t);
    return t * t * t;
}

inline double ease_out_expo_soft(double t) {
    t = clamp01(t);
    return (t >= 1.0) ? 1.0 : (1.0 - std::pow(2.0, -7.5 * t)) / (1.0 - std::pow(2.0, -7.5));
}

inline double cubic_bezier_y(double x1, double y1, double x2, double y2, double x) {
    x = clamp01(x);
    double lo = 0.0, hi = 1.0, u = x;
    for (int i = 0; i < 12; ++i) {
        double inv = 1.0 - u;
        double bx = 3.0 * inv * inv * u * x1 + 3.0 * inv * u * u * x2 + u * u * u;
        if (bx < x) lo = u; else hi = u;
        u = 0.5 * (lo + hi);
    }
    double inv = 1.0 - u;
    return 3.0 * inv * inv * u * y1 + 3.0 * inv * u * u * y2 + u * u * u;
}

enum class StyleKind {
    LiquidGlass,
    Sequoia,
    M3Expressive,
    OneUI,
    Nothing,
    Fluent,
};

struct GenieShaderState {
    OpenGL::program_t program;
    bool ready = false;
    bool failed = false;

    bool ensure_ready() {
        if (failed) return false;
        if (!ready) {
            program.compile(ANIM_VERT_SHADER, ANIM_FRAG_SHADER);
            if (program.get_program_id(wf::TEXTURE_TYPE_RGBA) == 0) {
                failed = true;
                return false;
            }
            ready = true;
        }
        return true;
    }

    void free_resources() {
        wf::gles::run_in_context_if_gles([this]() {
            if (ready) {
                program.free_resources();
                ready = false;
            }
        });
    }
};

inline GenieShaderState& genie_shader() {
    static GenieShaderState st;
    return st;
}

/* Real GLES2 Genie hourglass warp transformer for macOS 26 / Sequoia minimize & restore. */
class PlumeGenieNode : public wf::scene::transformer_base_node_t {
  public:
    float progress = 0.0f; /* 0 = normal window, 1 = funnelled into bottom dock */
    float target_x = 0.0f;
    float target_y = 0.0f;
    float target_w = 48.0f;
    bool tighter = false; /* Sequoia uses tighter curve than Tahoe Liquid Glass */

    PlumeGenieNode() : wf::scene::transformer_base_node_t(false) {}

    void set_target(wayfire_view view) {
        auto output = view->get_output();
        const auto area = output ? output->get_relative_geometry() : wf::geometry_t{0, 0, 1280, 720};
        target_x = area.x + area.width * 0.5;
        target_y = area.y + area.height - 28;
        if (auto top = wf::toplevel_cast(view)) {
            auto icon = top->get_minimize_hint();
            if (icon.width > 0 && icon.height > 0) {
                target_x = icon.x + icon.width * 0.5;
                target_y = icon.y + icon.height * 0.5;
                target_w = std::clamp(icon.width, 16, 128);
                return;
            }
        }
        // The Plume dock can move to a different edge or change size.
        for (auto& candidate : wf::get_core().get_all_views()) {
            if (candidate->get_output() != output || !candidate->is_mapped() ||
                candidate->get_app_id() != "plume-dock") continue;
            auto dock = candidate->get_bounding_box();
            target_x = dock.x + dock.width * 0.5;
            target_y = dock.y + dock.height * 0.5;
            target_w = std::clamp(std::min(dock.width, dock.height) * 0.65, 24.0, 96.0);
            break;
        }
    }

    std::string stringify() const override { return "plume-genie"; }

    wf::geometry_t get_bounding_box() override {
        wf::geometry_t bbox = get_children_bounding_box();
        if (bbox.width <= 0 || bbox.height <= 0 || progress <= 0.001f) {
            return bbox;
        }
        const double radius = target_w * 0.5;
        double x1 = std::min(bbox.x, std::floor(target_x - radius));
        double y1 = std::min(bbox.y, std::floor(target_y - radius));
        double x2 = std::max(bbox.x + bbox.width, std::ceil(target_x + radius));
        double y2 = std::max(bbox.y + bbox.height, std::ceil(target_y + radius));
        return {x1, y1, std::max(1.0, x2 - x1), std::max(1.0, y2 - y1)};
    }

    class RenderInstance : public wf::scene::transformer_render_instance_t<PlumeGenieNode> {
      public:
        using wf::scene::transformer_render_instance_t<PlumeGenieNode>::transformer_render_instance_t;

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
            auto tex = get_texture(data.target.scale);
            if (!tex) return;
            wf::geometry_t bbox = self->get_children_bounding_box();
            if (bbox.width <= 0 || bbox.height <= 0) return;

            const double p = clamp01(self->progress);
            const float alpha = (float)(1.0 - smoothstep01(0.78, 1.0, p));
            if (alpha <= 0.002f) return;

            if (p <= 0.001) {
                data.pass->add_texture(tex, data.target, bbox, data.damage, alpha);
                return;
            }

            const float x0 = (float)bbox.x;
            const float y0 = (float)bbox.y;
            const float x1 = (float)(bbox.x + bbox.width);
            const float y1 = (float)(bbox.y + bbox.height);
            const float tx = self->target_x;
            const float ty = self->target_y;
            const float tw = self->target_w;

            // A straight zoom also works for side docks and software rendering.
            auto zoom = [&]() {
                double k = smoothstep01(0.0, 1.0, p);
                double scale = 1.0 + k * (std::min(1.0, tw / std::max(bbox.width, bbox.height)) - 1.0);
                double w = bbox.width * scale, h = bbox.height * scale;
                wf::geometry_t dest{
                    (1.0 - k) * (x0 + bbox.width * 0.5) + k * tx - w * 0.5,
                    (1.0 - k) * (y0 + bbox.height * 0.5) + k * ty - h * 0.5,
                    w, h,
                };
                data.pass->add_texture(tex, data.target, dest, data.damage, alpha);
            };
            if (!wf::get_core().is_gles2() || ty < y1) {
                zoom();
                return;
            }

            const double delay_top = self->tighter ? 0.12 : 0.20;
            const double end_bot = self->tighter ? 0.78 : 0.74;
            const double t_top = smoothstep01(delay_top, 1.0, p);
            const double t_bot = smoothstep01(0.0, end_bot, p);
            const double funnel = smoothstep01(0.0, self->tighter ? 0.68 : 0.56, p);
            const double row_y_top = y0 + (ty - y0) * t_top;
            const double row_y_bot = y1 + (ty - y1) * t_bot;

            constexpr int STRIPS = 64;
            constexpr int VERTICES = (STRIPS + 1) * 2;
            struct Vertex { float x, y, u, v, width; };
            Vertex vertices[VERTICES];
            for (int i = 0; i <= STRIPS; ++i) {
                double v = (double)i / (double)STRIPS;
                double py = row_y_top + (row_y_bot - row_y_top) * v;
                double frac = clamp01((py - y0) / std::max(1.0, (double)ty - (double)y0));
                double s = frac * frac * (3.0 - 2.0 * frac);
                if (!self->tighter) {
                    s = std::pow(s, 0.90);
                }
                double squeeze = funnel * s;
                float left = x0 + ((tx - tw * 0.5) - x0) * squeeze;
                float right = x1 + ((tx + tw * 0.5) - x1) * squeeze;
                float width = right - left;
                float uv_y = 1.0 - v;
                vertices[2 * i] = {left, (float)py, 0, uv_y, width};
                vertices[2 * i + 1] = {right, (float)py, width, uv_y, width};
            }

            bool rendered = false;
            data.pass->custom_gles_subpass(data.target, [&]() {
                auto& sh = genie_shader();
                if (!sh.ensure_ready()) return;
                wf::gles_texture_t gles_tex{tex};
                auto& prog = sh.program;
                if (prog.get_program_id(gles_tex.type) == 0) return;
                prog.use(gles_tex.type);
                prog.set_active_texture(gles_tex);

                glm::mat4 mvp = wf::gles::render_target_orthographic_projection(data.target);
                prog.uniformMatrix4f("u_mvp", mvp);
                prog.uniform1f("u_alpha", alpha);

                GL_CALL(glBindBuffer(GL_ARRAY_BUFFER, 0));
                prog.attrib_pointer("position", 2, sizeof(Vertex), &vertices[0].x);
                prog.attrib_pointer("uvPosition", 3, sizeof(Vertex), &vertices[0].u);

                wf::gles::for_each_scissor_rect(data.target, data.damage, [&]() {
                    GL_CALL(glDrawArrays(GL_TRIANGLE_STRIP, 0, VERTICES));
                });

                GL_CALL(glBindTexture(gles_tex.target, 0));
                prog.deactivate();
                rendered = true;
            });

            if (!rendered) zoom();
        }
    };

    void gen_render_instances(std::vector<wf::scene::render_instance_uptr>& instances,
        wf::scene::damage_callback push_damage, wf::output_t *shown_on) override {
        instances.push_back(std::make_unique<RenderInstance>(this, std::move(push_damage), shown_on));
    }
};

class PlumeStyleAnimation : public wf::animate::animation_base_t {
    StyleKind kind;
    wf::animate::animation_type anim_type = wf::animate::ANIMATION_TYPE_MAP;
    std::weak_ptr<wf::view_interface_t> weak_view;
    std::shared_ptr<wf::scene::view_2d_transformer_t> tr2d;
    std::shared_ptr<PlumeGenieNode> genie;
    std::chrono::steady_clock::time_point start_time;
    int duration_ms = 240;
    bool reversed = false;
    bool finished = false;
    std::string tr_name;

    static int default_ms(StyleKind k, wf::animate::animation_type t) {
        const bool hide = (t & WF_ANIMATE_HIDING_ANIMATION) != 0;
        const bool min_state = (t & WF_ANIMATE_MINIMIZE_STATE_ANIMATION) != 0;
        switch (k) {
            case StyleKind::LiquidGlass:
                if (min_state) return 360;
                return hide ? 190 : 340;
            case StyleKind::Sequoia:
                if (min_state) return 300;
                return hide ? 150 : 230;
            case StyleKind::M3Expressive:
                if (min_state) return 260;
                return hide ? 190 : 360;
            case StyleKind::OneUI:
                if (min_state) return 300;
                return hide ? 230 : 380;
            case StyleKind::Nothing:
                if (min_state) return 75;
                return hide ? 85 : 110;
            case StyleKind::Fluent:
                if (min_state) return 210;
                return hide ? 150 : 220;
        }
        return 220;
    }

    bool uses_genie() const {
        return (kind == StyleKind::LiquidGlass || kind == StyleKind::Sequoia)
            && (anim_type & WF_ANIMATE_MINIMIZE_STATE_ANIMATION) != 0;
    }

    void detach() {
        if (auto v = weak_view.lock()) {
            auto root = v->get_transformed_node();
            root->begin_transform_update();
            if (tr2d) {
                root->rem_transformer(tr2d);
            }
            if (genie) {
                root->rem_transformer(genie);
            }
            root->end_transform_update();
            v->damage();
        }
        tr2d.reset();
        genie.reset();
    }

  public:
    explicit PlumeStyleAnimation(StyleKind k) : kind(k) {}

    void init(wayfire_view view, wf::animation_description_t, wf::animate::animation_type type) override {
        anim_type = type;
        weak_view = view->weak_from_this();
        duration_ms = default_ms(kind, type);
        start_time = std::chrono::steady_clock::now();
        reversed = false;
        finished = false;
        tr_name = "plume-anim-tr";

        auto root = view->get_transformed_node();
        root->begin_transform_update();
        if (uses_genie()) {
            genie = std::make_shared<PlumeGenieNode>();
            genie->tighter = (kind == StyleKind::Sequoia);
            genie->set_target(view);
            genie->progress = (type & WF_ANIMATE_HIDING_ANIMATION) ? 0.0f : 1.0f;
            root->add_transformer(genie, wf::TRANSFORMER_2D + 5, tr_name);
        } else {
            tr2d = std::make_shared<wf::scene::view_2d_transformer_t>(view);
            root->add_transformer(tr2d, wf::TRANSFORMER_2D + 5, tr_name);
        }
        root->end_transform_update();
        apply_frame(0.0);
    }

    void reverse() override {
        auto now = std::chrono::steady_clock::now();
        double elapsed = std::chrono::duration<double, std::milli>(now - start_time).count();
        double rem = std::clamp(duration_ms - elapsed, 0.0, (double)duration_ms);
        start_time = now - std::chrono::milliseconds((int)std::round(rem));
        reversed = !reversed;
    }

    void apply_frame(double t_norm) {
        auto view = weak_view.lock();
        if (!view) return;
        const bool base_hide = (anim_type & WF_ANIMATE_HIDING_ANIMATION) != 0;
        const bool hiding = reversed ? !base_hide : base_hide;
        const bool min_state = (anim_type & WF_ANIMATE_MINIMIZE_STATE_ANIMATION) != 0;
        const double t = clamp01(t_norm);

        auto root = view->get_transformed_node();
        root->begin_transform_update();

        if (genie) {
            genie->progress = (float)(hiding ? t : (1.0 - t));
            root->end_transform_update();
            view->damage();
            return;
        }
        if (!tr2d) {
            root->end_transform_update();
            return;
        }

        double sx = 1.0, sy = 1.0, ty = 0.0, a = 1.0;

        // When a window changes direction mid-flight, retrace its current
        // curve. The launch and close curves have different starting scales.
        const double phase = reversed ? 1.0 - t : t;
        switch (kind) {
            case StyleKind::LiquidGlass:
                if (!base_hide) {
                    double sp = damped_spring(phase, 0.78, 13.5);
                    sx = sy = 0.86 + 0.14 * sp;
                    a = smoothstep01(0.0, 0.48, phase);
                } else {
                    double e = cubic_bezier_y(0.24, 0.10, 0.42, 1.0, phase);
                    sx = sy = 1.0 - 0.075 * e;
                    a = 1.0 - smoothstep01(0.0, 1.0, phase);
                }
                break;

            case StyleKind::Sequoia:
                if (!base_hide) {
                    double e = cubic_bezier_y(0.22, 1.0, 0.36, 1.0, phase);
                    sx = sy = 0.92 + 0.08 * e;
                    a = smoothstep01(0.0, 0.55, phase);
                } else {
                    sx = sy = 1.0 - 0.04 * ease_out_cubic(phase);
                    a = 1.0 - smoothstep01(0.0, 1.0, phase);
                }
                break;

            case StyleKind::M3Expressive:
                if (!base_hide) {
                    double sp = damped_spring(phase, 0.65, 16.5);
                    sx = sy = 0.85 + 0.15 * sp;
                    ty = 26.0 * (1.0 - sp);
                    a = smoothstep01(0.0, 0.34, phase);
                } else {
                    double e = cubic_bezier_y(0.3, 0.0, 0.8, 0.15, phase);
                    sx = sy = 1.0 - (min_state ? 0.22 : 0.12) * e;
                    ty = (min_state ? 90.0 : 18.0) * e;
                    a = 1.0 - e;
                }
                break;

            case StyleKind::OneUI:
                if (!base_hide) {
                    double e = cubic_bezier_y(0.22, 0.25, 0.0, 1.0, phase);
                    sx = sy = 0.92 + 0.08 * e;
                    ty = (min_state ? 96.0 : 38.0) * (1.0 - e);
                    a = smoothstep01(0.0, 0.45, phase);
                } else {
                    double e = ease_in_cubic(phase);
                    sx = sy = 1.0 - (min_state ? 0.16 : 0.05) * e;
                    ty = (min_state ? 120.0 : 24.0) * e;
                    a = 1.0 - e;
                }
                break;

            case StyleKind::Nothing: {
                /* Crisp mechanical quantized reveal (zero bounce, dot-matrix step feel). */
                double q = std::floor(phase * 6.0) / 6.0;
                if (phase >= 0.99) q = 1.0;
                if (!base_hide) {
                    sx = sy = 0.985 + 0.015 * q;
                    a = q;
                } else {
                    sx = sy = 1.0 - 0.015 * q;
                    a = 1.0 - q;
                }
                break;
            }

            case StyleKind::Fluent:
                if (!base_hide) {
                    /* Exact Microsoft Fluent 2 FastInvoke curve (0.1, 0.9, 0.2, 1.0). */
                    double e = cubic_bezier_y(0.1, 0.9, 0.2, 1.0, phase);
                    sx = sy = 0.94 + 0.06 * e;
                    ty = (min_state ? 64.0 : 22.0) * (1.0 - e);
                    a = smoothstep01(0.0, 0.50, phase);
                } else {
                    double e = ease_in_cubic(phase);
                    sx = sy = 1.0 - (min_state ? 0.14 : 0.04) * e;
                    ty = (min_state ? 80.0 : 10.0) * e;
                    a = 1.0 - e;
                }
                break;
        }

        tr2d->scale_x = (float)sx;
        tr2d->scale_y = (float)sy;
        tr2d->translation_y = (float)ty;
        tr2d->alpha = (float)clamp01(a);
        root->end_transform_update();
        view->damage();
    }

    bool step() override {
        if (finished) return false;
        auto view = weak_view.lock();
        if (!view) {
            finished = true;
            return false;
        }
        auto now = std::chrono::steady_clock::now();
        double elapsed = std::chrono::duration<double, std::milli>(now - start_time).count();
        double t = clamp01(elapsed / std::max(1, duration_ms));
        apply_frame(t);
        if (t >= 1.0) {
            finished = true;
            detach();
            return false;
        }
        return true;
    }

    ~PlumeStyleAnimation() override {
        detach();
    }
};

inline void register_effect(wf::animate::animate_effects_registry_t *reg,
    const char *name, StyleKind kind) {
    reg->register_effect(name, wf::animate::effect_description_t{
        .generator = [kind]() { return std::make_unique<PlumeStyleAnimation>(kind); },
        .default_duration = []() -> std::optional<wf::animation_description_t> {
            return std::nullopt;
        },
    });
}

inline void register_effects() {
    wf::shared_data::ref_ptr_t<wf::animate::animate_effects_registry_t> reg;
    register_effect(reg.get(), "plume-liquid-glass", StyleKind::LiquidGlass);
    register_effect(reg.get(), "plume-sequoia", StyleKind::Sequoia);
    register_effect(reg.get(), "plume-m3", StyleKind::M3Expressive);
    register_effect(reg.get(), "plume-oneui", StyleKind::OneUI);
    register_effect(reg.get(), "plume-nothing", StyleKind::Nothing);
    register_effect(reg.get(), "plume-fluent", StyleKind::Fluent);
}

inline void unregister_effects() {
    wf::shared_data::ref_ptr_t<wf::animate::animate_effects_registry_t> reg;
    for (const char *name : {
        "plume-liquid-glass",
        "plume-sequoia",
        "plume-m3",
        "plume-oneui",
        "plume-nothing",
        "plume-fluent",
    }) {
        reg->unregister_effect(name);
    }
    genie_shader().free_resources();
}

} // namespace plume_anim
