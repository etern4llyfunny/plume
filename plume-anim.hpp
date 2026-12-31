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
#include <wayfire/view.hpp>
#include <wayfire/view-transform.hpp>
#include <wayfire/plugins/animate/animate.hpp>
#include <wayfire/plugins/common/shared-core-data.hpp>
#include <wayfire/util/duration.hpp>

#include <algorithm>
#include <chrono>
#include <cmath>
#include <memory>
#include <string>
#include <vector>

namespace plume_anim {

static constexpr const char *ANIM_VERT_SHADER = R"(
#version 100
attribute mediump vec2 position;
attribute highp vec2 uvPosition;
varying highp vec2 v_uv;
uniform mat4 u_mvp;
void main() {
    gl_Position = u_mvp * vec4(position, 0.0, 1.0);
    v_uv = uvPosition;
}
)";

static constexpr const char *ANIM_FRAG_SHADER = R"(
#version 100
precision mediump float;
@builtin_ext@
@builtin@
varying highp vec2 v_uv;
uniform highp float u_alpha;
void main() {
    gl_FragColor = get_pixel(v_uv) * u_alpha;
}
)";

inline double clamp01(double v) {
    return std::clamp(v, 0.0, 1.0);
}

inline double smoothstep01(double e0, double e1, double x) {
    double t = clamp01((x - e0) / std::max(1e-6, e1 - e0));
    return t * t * (3.0 - 2.0 * t);
}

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

    std::string stringify() const override { return "plume-genie"; }

    wf::geometry_t get_bounding_box() override {
        wf::geometry_t bbox = get_children_bounding_box();
        if (bbox.width <= 0 || bbox.height <= 0 || progress <= 0.001f) {
            return bbox;
        }
        double x1 = std::min<double>(bbox.x, std::floor(target_x - target_w));
        double y1 = std::min<double>(bbox.y, std::floor(target_y - 4.0f));
        double x2 = std::max<double>(bbox.x + bbox.width, std::ceil(target_x + target_w));
        double y2 = std::max<double>(bbox.y + bbox.height, std::ceil(target_y + 4.0f));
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
            const float alpha = (float)(1.0 - smoothstep01(0.84, 1.0, p));
            if (alpha <= 0.002f) return;

            if (!wf::get_core().is_gles2() || p <= 0.001) {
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

            const double delay_top = self->tighter ? 0.24 : 0.30;
            const double end_bot = self->tighter ? 0.68 : 0.72;
            const double t_top = smoothstep01(delay_top, 1.0, p);
            const double t_bot = smoothstep01(0.0, end_bot, p);
            const double funnel = smoothstep01(0.0, 0.52, p);

            constexpr int STRIPS = 48;
            float verts[STRIPS * 6 * 2];
            float uvs[STRIPS * 6 * 2];

            auto row_geom = [&](int i, float& lx, float& rx, float& ry, float& uv_y) {
                double v = (double)i / (double)STRIPS;
                double row_y_top = y0 + (ty - y0) * t_top;
                double row_y_bot = y1 + (ty - y1) * t_bot;
                double py = row_y_top + (row_y_bot - row_y_top) * v;
                double frac = clamp01((py - y0) / std::max(1.0, (double)ty - (double)y0));
                double s = frac * frac * (3.0 - 2.0 * frac);
                if (!self->tighter) {
                    s = std::pow(s, 0.90);
                }
                double squeeze = funnel * s;
                lx = (float)(x0 + ((tx - tw * 0.5) - x0) * squeeze);
                rx = (float)(x1 + ((tx + tw * 0.5) - x1) * squeeze);
                ry = (float)py;
                uv_y = (float)(1.0 - v);
            };

            int vi = 0;
            for (int i = 0; i < STRIPS; ++i) {
                float lx0, rx0, ry0, v0;
                float lx1, rx1, ry1, v1;
                row_geom(i, lx0, rx0, ry0, v0);
                row_geom(i + 1, lx1, rx1, ry1, v1);

                const float tri_v[12] = {
                    lx0, ry0,  rx0, ry0,  rx1, ry1,
                    lx0, ry0,  rx1, ry1,  lx1, ry1,
                };
                const float tri_u[12] = {
                    0.0f, v0,  1.0f, v0,  1.0f, v1,
                    0.0f, v0,  1.0f, v1,  0.0f, v1,
                };
                for (int k = 0; k < 12; ++k) {
                    verts[vi] = tri_v[k];
                    uvs[vi] = tri_u[k];
                    ++vi;
                }
            }

            bool rendered = false;
            data.pass->custom_gles_subpass(data.target, [&]() {
                auto& sh = genie_shader();
                if (!sh.ensure_ready()) return;
                wf::gles_texture_t gles_tex{tex};
                auto& prog = sh.program;
                prog.use(gles_tex.type);
                prog.set_active_texture(gles_tex);

                glm::mat4 mvp = wf::gles::render_target_orthographic_projection(data.target);
                prog.uniformMatrix4f("u_mvp", mvp);
                prog.uniform1f("u_alpha", alpha);

                GL_CALL(glBindBuffer(GL_ARRAY_BUFFER, 0));
                prog.attrib_pointer("position", 2, 0, verts);
                prog.attrib_pointer("uvPosition", 2, 0, uvs);

                wf::gles::for_each_scissor_rect(data.target, data.damage, [&]() {
                    GL_CALL(glDrawArrays(GL_TRIANGLES, 0, STRIPS * 6));
                });

                GL_CALL(glBindTexture(gles_tex.target, 0));
                prog.deactivate();
                rendered = true;
            });

            if (!rendered) {
                double sx = std::max(0.05, 1.0 - p * 0.85);
                wf::geometry_t fb{
                    std::round((double)tx - (bbox.width * sx) * 0.5),
                    std::round((double)y0 + ((double)ty - (double)y0) * p),
                    std::max(1.0, std::round(bbox.width * sx)),
                    std::max(1.0, std::round(bbox.height * sx)),
                };
                data.pass->add_texture(tex, data.target, fb, data.damage, alpha);
            }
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
                if (min_state) return 380;
                return hide ? 210 : 340;
            case StyleKind::Sequoia:
                if (min_state) return 330;
                return hide ? 170 : 230;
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
            wf::geometry_t out_geom{0, 0, 1280, 720};
            if (auto out = view->get_output()) {
                out_geom = out->get_relative_geometry();
            }
            genie->target_x = (float)(out_geom.x + out_geom.width * 0.5);
            genie->target_y = (float)(out_geom.y + out_geom.height - 28.0);
            genie->target_w = 56.0f;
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

        switch (kind) {
            case StyleKind::LiquidGlass:
                if (!hiding) {
                    double sp = damped_spring(t, 0.78, 13.5);
                    sx = sy = 0.86 + 0.14 * sp;
                    a = smoothstep01(0.0, 0.48, t);
                } else {
                    double e = ease_in_cubic(t);
                    sx = sy = 1.0 - 0.10 * e;
                    a = 1.0 - e;
                }
                break;

            case StyleKind::Sequoia:
                if (!hiding) {
                    double e = cubic_bezier_y(0.22, 1.0, 0.36, 1.0, t);
                    sx = sy = 0.92 + 0.08 * e;
                    a = smoothstep01(0.0, 0.55, t);
                } else {
                    double e = ease_in_cubic(t);
                    sx = sy = 1.0 - 0.04 * e;
                    a = 1.0 - e;
                }
                break;

            case StyleKind::M3Expressive:
                if (!hiding) {
                    double sp = damped_spring(t, 0.65, 16.5);
                    sx = sy = 0.85 + 0.15 * sp;
                    ty = 26.0 * (1.0 - sp);
                    a = smoothstep01(0.0, 0.34, t);
                } else {
                    double e = cubic_bezier_y(0.3, 0.0, 0.8, 0.15, t);
                    sx = sy = 1.0 - (min_state ? 0.22 : 0.12) * e;
                    ty = (min_state ? 90.0 : 18.0) * e;
                    a = 1.0 - e;
                }
                break;

            case StyleKind::OneUI:
                if (!hiding) {
                    double e = cubic_bezier_y(0.22, 0.25, 0.0, 1.0, t);
                    sx = sy = 0.92 + 0.08 * e;
                    ty = (min_state ? 96.0 : 38.0) * (1.0 - e);
                    a = smoothstep01(0.0, 0.45, t);
                } else {
                    double e = ease_in_cubic(t);
                    sx = sy = 1.0 - (min_state ? 0.16 : 0.05) * e;
                    ty = (min_state ? 120.0 : 24.0) * e;
                    a = 1.0 - e;
                }
                break;

            case StyleKind::Nothing: {
                /* Crisp mechanical quantized reveal (zero bounce, dot-matrix step feel). */
                double q = std::floor(t * 6.0) / 6.0;
                if (t >= 0.99) q = 1.0;
                if (!hiding) {
                    sx = sy = 0.985 + 0.015 * q;
                    a = q;
                } else {
                    sx = sy = 1.0 - 0.015 * q;
                    a = 1.0 - q;
                }
                break;
            }

            case StyleKind::Fluent:
                if (!hiding) {
                    /* Exact Microsoft Fluent 2 FastInvoke curve (0.1, 0.9, 0.2, 1.0). */
                    double e = cubic_bezier_y(0.1, 0.9, 0.2, 1.0, t);
                    sx = sy = 0.94 + 0.06 * e;
                    ty = (min_state ? 64.0 : 22.0) * (1.0 - e);
                    a = smoothstep01(0.0, 0.50, t);
                } else {
                    double e = ease_in_cubic(t);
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
