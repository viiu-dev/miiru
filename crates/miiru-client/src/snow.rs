use std::{cell::RefCell, rc::Rc};

use leptos::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

struct Snowflake {
    x: f64,
    y: f64,
    r: f64,
    depth: f64,
    vy: f64,
    vx: f64,
    phase_a: f64,
    phase_b: f64,
    sway: f64,
    alpha: f64,
    twinkle: f64,
    crystal: bool,
}

struct Lcg(u64);

impl Lcg {
    fn next_f64(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 11) as f64) / ((1_u64 << 53) as f64)
    }
}

/// Deterministic 1D smooth value noise for non-repeating organic snowbank contours.
fn hash1d(n: i32, seed: u32) -> f64 {
    let mut x = (n as u32).wrapping_mul(0x27d4_eb2d) ^ seed.wrapping_mul(0x1656_67b1);
    x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    x ^= x >> 16;
    f64::from(x) / f64::from(u32::MAX)
}

fn smooth_noise_1d(x: f64, seed: u32) -> f64 {
    let xi = x.floor() as i32;
    let frac = x - f64::from(xi);
    let u = frac * frac * (3.0 - 2.0 * frac);
    let a = hash1d(xi, seed);
    let b = hash1d(xi + 1, seed);
    a + (b - a) * u
}

fn fbm_1d(x: f64, seed: u32) -> f64 {
    let mut val = 0.0;
    let mut amp = 0.52;
    let mut freq = 1.0;
    let mut norm = 0.0;
    for octave in 0..4_u32 {
        val += amp * smooth_noise_1d(x * freq, seed.wrapping_add(octave * 101));
        norm += amp;
        amp *= 0.48;
        freq *= 2.08;
    }
    val / norm
}

struct SnowbankProfile {
    width: i32,
    front: Vec<f64>,
    back: Vec<f64>,
}

impl SnowbankProfile {
    fn build(width: i32) -> Self {
        let w = width.max(16) as usize;
        let step = 2_usize;
        let samples = (w / step) + 2;
        let mut front = Vec::with_capacity(samples);
        let mut back = Vec::with_capacity(samples);
        let wf = w as f64;

        for i in 0..samples {
            let px = (i * step) as f64;
            let t = (px / wf).clamp(0.0, 1.0);
            // Smooth rounded-corner taper on both ends so the drift hugs the window's border-radius.
            let edge_px = 18.0_f64.min(wf * 0.12);
            let left_taper = (px / edge_px).clamp(0.0, 1.0);
            let right_taper = ((wf - px) / edge_px).clamp(0.0, 1.0);
            let taper = (left_taper.min(right_taper)).powf(0.65);

            // Multi-octave organic mounds (no repeating pattern across the full window width).
            let broad = fbm_1d(px / 115.0, 0x1337);
            let detail = smooth_noise_1d(px / 24.0, 0x9E37);
            let h_front = (2.2 + broad * 6.4 + detail * 1.4) * taper;

            let back_broad = fbm_1d((px + 37.0) / 135.0, 0x51A7);
            let h_back = (2.6 + back_broad * 7.8) * taper * (0.85 + 0.15 * (t * std::f64::consts::PI).sin());

            front.push(h_front);
            back.push(h_back.max(h_front * 0.72));
        }

        Self {
            width,
            front,
            back,
        }
    }

    fn draw(
        &self,
        ctx: &CanvasRenderingContext2d,
        left: f64,
        top: f64,
        width: f64,
        light_theme: bool,
    ) {
        let step = 2.0;
        let base_y = top + 1.0;

        ctx.save();

        // 1. Subtle recessed back-ridge drift for 3D depth.
        ctx.begin_path();
        ctx.move_to(left, base_y);
        for (i, &h) in self.back.iter().enumerate() {
            let x = left + ((i as f64) * step).min(width);
            ctx.line_to(x, base_y - h);
        }
        ctx.line_to(left + width, base_y);
        ctx.close_path();
        if light_theme {
            ctx.set_fill_style_str("rgba(182, 204, 232, 0.55)");
        } else {
            ctx.set_fill_style_str("rgba(154, 178, 208, 0.36)");
        }
        ctx.fill();

        // 2. Main snowbank body with vertical frost shading gradient.
        ctx.begin_path();
        ctx.move_to(left, base_y);
        for (i, &h) in self.front.iter().enumerate() {
            let x = left + ((i as f64) * step).min(width);
            ctx.line_to(x, base_y - h);
        }
        ctx.line_to(left + width, base_y);
        ctx.close_path();

        let grad = ctx.create_linear_gradient(0.0, base_y - 10.5, 0.0, base_y + 1.0);
        if light_theme {
            let _ = grad.add_color_stop(0.0, "#f5f9ff");
            let _ = grad.add_color_stop(0.55, "#dde9f8");
            let _ = grad.add_color_stop(1.0, "#b8cee8");
        } else {
            let _ = grad.add_color_stop(0.0, "#eef5fd");
            let _ = grad.add_color_stop(0.55, "#cad9ec");
            let _ = grad.add_color_stop(1.0, "#8fa5c0");
        }
        ctx.set_fill_style_canvas_gradient(&grad);
        ctx.fill();

        // 3. Crisp sunlit upper rim highlight along the snow crest.
        ctx.begin_path();
        for (i, &h) in self.front.iter().enumerate() {
            let x = left + ((i as f64) * step).min(width);
            let y = base_y - h;
            if i == 0 {
                ctx.move_to(x, y);
            } else {
                ctx.line_to(x, y);
            }
        }
        ctx.set_line_width(1.0);
        if light_theme {
            ctx.set_stroke_style_str("rgba(255, 255, 255, 0.92)");
        } else {
            ctx.set_stroke_style_str("rgba(255, 255, 255, 0.78)");
        }
        ctx.stroke();

        // 4. Delicate contact shadow along the window's top border edge.
        ctx.begin_path();
        ctx.move_to(left + 8.0, base_y + 0.5);
        ctx.line_to(left + width - 8.0, base_y + 0.5);
        ctx.set_line_width(1.0);
        if light_theme {
            ctx.set_stroke_style_str("rgba(105, 132, 168, 0.35)");
        } else {
            ctx.set_stroke_style_str("rgba(0, 0, 0, 0.38)");
        }
        ctx.stroke();

        ctx.restore();
    }
}

fn spawn_flakes(width: f64, height: f64) -> Vec<Snowflake> {
    let count = ((width * height) / 14_500.0).round().clamp(40.0, 115.0) as usize;
    let mut rng = Lcg(0x5A0F_1A4E_2026_1210 ^ (width as u64).wrapping_mul(31));
    (0..count)
        .map(|_| {
            // Skew depth toward distant/mid flakes so foreground bokeh flakes feel natural and rare.
            let raw = rng.next_f64();
            let depth = raw * raw;
            let r = 0.65 + depth * 2.95;
            Snowflake {
                x: rng.next_f64() * width,
                y: rng.next_f64() * height,
                r,
                depth,
                vy: 10.0 + depth * 32.0 + rng.next_f64() * 6.0,
                vx: (rng.next_f64() - 0.5) * 7.0,
                phase_a: rng.next_f64() * std::f64::consts::TAU,
                phase_b: rng.next_f64() * std::f64::consts::TAU,
                sway: 4.5 + depth * 15.0,
                alpha: 0.22 + depth * 0.62,
                twinkle: 0.7 + rng.next_f64() * 1.4,
                crystal: depth > 0.76 && rng.next_f64() > 0.55,
            }
        })
        .collect()
}

fn is_light_theme_active() -> bool {
    let theme = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| {
            d.query_selector(".miiru-app[data-ak-theme]")
                .ok()
                .flatten()
                .and_then(|el| el.get_attribute("data-ak-theme"))
                .or_else(|| d.body().and_then(|b| b.get_attribute("data-ak-theme")))
        })
        .unwrap_or_default();
    matches!(
        theme.as_str(),
        "light" | "catppuccin-latte" | "rose-pine-dawn"
    )
}

/// Locates the single primary main window element on the current view so snow accumulates
/// ONLY on the main window border and never copies itself onto multiple inner panels.
fn find_main_window_rect(vh: f64) -> Option<(f64, f64, f64)> {
    let doc = web_sys::window()?.document()?;
    if doc.fullscreen_element().is_some() {
        return None;
    }

    // Priority order for the single main window per page:
    // 1. Active video player window (when visible)
    // 2. Active Settings main content window
    // 3. Active Search / Library / Study / Statistics primary top container
    let selectors = [
        ".miiru-main.is-player-stage .ak-player:not([data-fullscreen])",
        ".miiru-main .miiru-settings-body > .ak-section",
        ".miiru-main .miiru-search-surface",
        ".miiru-main .study-shell",
        ".miiru-main .ak-section",
    ];

    for sel in selectors {
        if let Ok(nodes) = doc.query_selector_all(sel) {
            for idx in 0..nodes.length() {
                let Some(node) = nodes.get(idx) else {
                    continue;
                };
                let Ok(el) = node.dyn_into::<web_sys::Element>() else {
                    continue;
                };
                let rect = el.get_bounding_client_rect();
                if rect.width() >= 220.0
                    && rect.height() >= 80.0
                    && rect.top() > 8.0
                    && rect.top() < vh - 24.0
                {
                    return Some((rect.left(), rect.top(), rect.width()));
                }
            }
        }
    }
    None
}

fn draw_flake(
    ctx: &CanvasRenderingContext2d,
    f: &Snowflake,
    r: u8,
    g: u8,
    b: u8,
    alpha: f64,
) {
    if f.depth > 0.55 && f.r >= 2.0 {
        // Soft radial bokeh glow for nearer flakes.
        if let Ok(grad) = ctx.create_radial_gradient(f.x, f.y, 0.0, f.x, f.y, f.r * 1.45) {
            let _ = grad.add_color_stop(0.0, &format!("rgba({r},{g},{b},{alpha:.3})"));
            let _ = grad.add_color_stop(0.55, &format!("rgba({r},{g},{b},{:.3})", alpha * 0.6));
            let _ = grad.add_color_stop(1.0, &format!("rgba({r},{g},{b},0)"));
            ctx.begin_path();
            let _ = ctx.arc(f.x, f.y, f.r * 1.45, 0.0, std::f64::consts::TAU);
            ctx.set_fill_style_canvas_gradient(&grad);
            ctx.fill();
        }
        if f.crystal {
            // Subtle crystalline 6-ray star glint on rare foreground flakes.
            ctx.save();
            ctx.translate(f.x, f.y).ok();
            ctx.rotate(f.phase_a).ok();
            ctx.set_stroke_style_str(&format!("rgba({r},{g},{b},{:.3})", alpha * 0.55));
            ctx.set_line_width(0.75);
            let arm = f.r * 1.35;
            for k in 0..3 {
                let angle = (k as f64) * std::f64::consts::FRAC_PI_3;
                let dx = angle.cos() * arm;
                let dy = angle.sin() * arm;
                ctx.begin_path();
                ctx.move_to(-dx, -dy);
                ctx.line_to(dx, dy);
                ctx.stroke();
            }
            ctx.restore();
        }
    } else {
        ctx.begin_path();
        let _ = ctx.arc(f.x, f.y, f.r, 0.0, std::f64::consts::TAU);
        ctx.set_fill_style_str(&format!("rgba({r},{g},{b},{alpha:.3})"));
        ctx.fill();
    }
}

#[component]
pub fn SnowOverlay(#[prop(into)] enabled: Signal<bool>) -> impl IntoView {
    let canvas_ref = NodeRef::<leptos::html::Canvas>::new();

    Effect::new(move |_| {
        if !enabled.get() {
            return;
        }
        let Some(canvas) = canvas_ref.get() else {
            return;
        };
        let Some(win) = web_sys::window() else {
            return;
        };
        let reduced_motion = win
            .match_media("(prefers-reduced-motion: reduce)")
            .ok()
            .flatten()
            .is_some_and(|m| m.matches());
        if reduced_motion {
            return;
        }

        let active = Rc::new(RefCell::new(true));
        let raf_id = Rc::new(RefCell::new(Option::<i32>::None));
        let flakes = Rc::new(RefCell::new(Vec::<Snowflake>::new()));
        let bank_cache = Rc::new(RefCell::new(Option::<SnowbankProfile>::None));
        let last_ts = Rc::new(RefCell::new(Option::<f64>::None));

        let resize_canvas = {
            let canvas = canvas.clone();
            let flakes = flakes.clone();
            move || -> (f64, f64, f64) {
                let Some(w) = web_sys::window() else {
                    return (0.0, 0.0, 1.0);
                };
                let vw = w
                    .inner_width()
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1280.0)
                    .max(1.0);
                let vh = w
                    .inner_height()
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(720.0)
                    .max(1.0);
                let dpr = w.device_pixel_ratio().clamp(1.0, 2.0);
                let pw = (vw * dpr).round() as u32;
                let ph = (vh * dpr).round() as u32;
                if canvas.width() != pw || canvas.height() != ph {
                    canvas.set_width(pw);
                    canvas.set_height(ph);
                    *flakes.borrow_mut() = spawn_flakes(vw, vh);
                } else if flakes.borrow().is_empty() {
                    *flakes.borrow_mut() = spawn_flakes(vw, vh);
                }
                (vw, vh, dpr)
            }
        };

        let _ = resize_canvas();

        let raf_cb: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::new(RefCell::new(None));
        let raf_cb_inner = raf_cb.clone();
        let active_loop = active.clone();
        let raf_id_loop = raf_id.clone();
        let flakes_loop = flakes.clone();
        let bank_loop = bank_cache.clone();
        let last_ts_loop = last_ts.clone();
        let canvas_loop: HtmlCanvasElement = canvas.clone();

        *raf_cb.borrow_mut() = Some(Closure::wrap(Box::new(move |ts: f64| {
            if !*active_loop.borrow() {
                return;
            }
            let Some(w) = web_sys::window() else {
                return;
            };
            let hidden = w.document().is_some_and(|d| d.hidden());
            let dt = {
                let mut prev = last_ts_loop.borrow_mut();
                let delta = prev.map_or(0.016, |p| ((ts - p) / 1000.0).clamp(0.0, 0.06));
                *prev = Some(ts);
                delta
            };

            if !hidden {
                let (vw, vh, dpr) = resize_canvas();
                if let Ok(Some(ctx_obj)) = canvas_loop.get_context("2d")
                    && let Ok(ctx) = ctx_obj.dyn_into::<CanvasRenderingContext2d>()
                {
                    let _ = ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
                    ctx.clear_rect(0.0, 0.0, vw, vh);

                    let light = is_light_theme_active();
                    let main_rect = find_main_window_rect(vh);

                    // Draw the single detailed organic snowbank resting on the main window's top border.
                    if let Some((left, top, width)) = main_rect {
                        let quantized_w = (width.round() as i32 / 4) * 4;
                        let mut cache = bank_loop.borrow_mut();
                        let needs_rebuild = cache
                            .as_ref()
                            .is_none_or(|p| (p.width - quantized_w).abs() > 4);
                        if needs_rebuild {
                            *cache = Some(SnowbankProfile::build(quantized_w.max(32)));
                        }
                        if let Some(profile) = cache.as_ref() {
                            profile.draw(&ctx, left, top, width, light);
                        }
                    }

                    // Draw multi-depth snowflakes with organic wind gusts.
                    let (r, g, b) = if light { (138, 168, 206) } else { (236, 245, 255) };
                    let t_sec = ts * 0.001;
                    let wind_gust = (t_sec * 0.23).sin() * 6.0 + (t_sec * 0.61).sin() * 3.0;

                    let mut list = flakes_loop.borrow_mut();
                    for f in list.iter_mut() {
                        let drift = (t_sec * 0.72 + f.phase_a).sin() * f.sway * 0.65
                            + (t_sec * 1.45 + f.phase_b).cos() * f.sway * 0.35;
                        f.y += f.vy * dt;
                        f.x += (f.vx + drift + wind_gust * (0.35 + f.depth * 0.65)) * dt;

                        // Gentle settle: flakes near the main window's top snowbank softly respawn above.
                        if let Some((left, top, width)) = main_rect
                            && f.depth > 0.35
                            && f.x >= left + 8.0
                            && f.x <= left + width - 8.0
                            && f.y >= top - 4.0
                            && f.y <= top + 2.0
                        {
                            f.y = -f.r * 3.0;
                            f.x = (f.x + vw * 0.37) % vw;
                        }

                        if f.y - f.r > vh {
                            f.y = -f.r * 2.5;
                            f.x = (f.x + vw) % vw;
                        }
                        if f.x < -10.0 {
                            f.x = vw + 8.0;
                        } else if f.x > vw + 10.0 {
                            f.x = -8.0;
                        }

                        let shimmer = 0.86 + 0.14 * (t_sec * f.twinkle + f.phase_b).sin();
                        draw_flake(&ctx, f, r, g, b, (f.alpha * shimmer).clamp(0.12, 0.92));
                    }
                }
            }

            if let Some(cb) = raf_cb_inner.borrow().as_ref()
                && let Ok(id) = w.request_animation_frame(cb.as_ref().unchecked_ref())
            {
                *raf_id_loop.borrow_mut() = Some(id);
            }
        }) as Box<dyn FnMut(f64)>));

        if let Some(cb) = raf_cb.borrow().as_ref()
            && let Ok(id) = win.request_animation_frame(cb.as_ref().unchecked_ref())
        {
            *raf_id.borrow_mut() = Some(id);
        }

        let cleanup_state = StoredValue::new_local((active, raf_id, raf_cb));
        on_cleanup(move || {
            let _ = cleanup_state.try_with_value(|(active_drop, raf_id_drop, raf_cb_drop)| {
                *active_drop.borrow_mut() = false;
                if let Some(id) = raf_id_drop.borrow_mut().take()
                    && let Some(w) = web_sys::window()
                {
                    let _ = w.cancel_animation_frame(id);
                }
                let _ = raf_cb_drop.borrow_mut().take();
            });
        });
    });

    view! {
        <Show when=move || enabled.get()>
            <canvas
                node_ref=canvas_ref
                class="miiru-snow-canvas"
                aria-hidden="true"
            />
        </Show>
    }
}
