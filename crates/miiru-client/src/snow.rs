use std::{cell::RefCell, rc::Rc};

use leptos::prelude::*;
use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{CanvasRenderingContext2d, Element, HtmlCanvasElement};

const BANK_STEP: usize = 2;
const MAX_PUFFS: usize = 48;
const DOM_SCAN_INTERVAL_MS: f64 = 250.0;
const MIN_BORDER_WIDTH: f64 = 200.0;
const MIN_BORDER_HEIGHT: f64 = 36.0;

const BORDER_SELECTORS: &str = concat!(
    ".miiru-main .ak-player:not([data-fullscreen]), ",
    ".miiru-main .ak-section, ",
    ".miiru-main .miiru-search-surface, ",
    ".miiru-main .grammar-list"
);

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

struct LandingPuff {
    local_x: f64,
    offset_y: f64,
    vx: f64,
    vy: f64,
    r: f64,
    age: f64,
    max_age: f64,
    alpha: f64,
}

#[derive(Clone, Copy, Debug)]
struct RectBox {
    left: f64,
    top: f64,
    width: f64,
    height: f64,
    radius: f64,
}

#[derive(Clone, Copy, Debug)]
struct BorderCandidate {
    doc_top: f64,
    width: f64,
    height: f64,
    is_player: bool,
}

/// Picks the single highest rendered border in document coordinates (`top + scrollY`),
/// completely independent of current scroll position so border snow never teleports on scroll.
fn pick_highest_border_index(candidates: &[BorderCandidate]) -> Option<usize> {
    let mut best: Option<(usize, BorderCandidate)> = None;
    for (idx, &cand) in candidates.iter().enumerate() {
        if cand.width < MIN_BORDER_WIDTH || cand.height < MIN_BORDER_HEIGHT {
            continue;
        }
        let replace = match best {
            None => true,
            Some((_, cur)) => {
                if cand.doc_top + 4.0 < cur.doc_top {
                    true
                } else if (cand.doc_top - cur.doc_top).abs() <= 4.0 {
                    (cand.is_player && !cur.is_player)
                        || (cand.is_player == cur.is_player && cand.width > cur.width)
                } else {
                    false
                }
            }
        };
        if replace {
            best = Some((idx, cand));
        }
    }
    best.map(|(idx, _)| idx)
}

fn point_fully_inside_rect(x: f64, y: f64, rect: RectBox, margin: f64) -> bool {
    x >= rect.left + margin
        && x <= rect.left + rect.width - margin
        && y >= rect.top + margin
        && y <= rect.top + rect.height - margin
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

struct SnowbankState {
    width: i32,
    taper: Vec<f64>,
    target_front: Vec<f64>,
    target_back: Vec<f64>,
    current_front: Vec<f64>,
    current_back: Vec<f64>,
    scratch: Vec<f64>,
    puffs: Vec<LandingPuff>,
    reveal: f64,
    age: f64,
    rng: Lcg,
}

impl SnowbankState {
    fn build_targets(width: i32) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
        let w = width.max(16) as usize;
        let samples = (w / BANK_STEP) + 2;
        let mut taper = Vec::with_capacity(samples);
        let mut front = Vec::with_capacity(samples);
        let mut back = Vec::with_capacity(samples);
        let wf = w as f64;

        for i in 0..samples {
            let px = (i * BANK_STEP) as f64;
            let t = (px / wf).clamp(0.0, 1.0);
            let edge_px = 18.0_f64.min(wf * 0.12);
            let left_taper = (px / edge_px).clamp(0.0, 1.0);
            let right_taper = ((wf - px) / edge_px).clamp(0.0, 1.0);
            let edge = left_taper.min(right_taper).powf(0.65);

            let broad = fbm_1d(px / 115.0, 0x1337);
            let detail = smooth_noise_1d(px / 24.0, 0x9E37);
            let h_front = (2.2 + broad * 6.4 + detail * 1.4) * edge;

            let back_broad = fbm_1d((px + 37.0) / 135.0, 0x51A7);
            let h_back =
                (2.6 + back_broad * 7.8) * edge * (0.85 + 0.15 * (t * std::f64::consts::PI).sin());

            taper.push(edge);
            front.push(h_front);
            back.push(h_back.max(h_front * 0.72));
        }

        (taper, front, back)
    }

    fn new(width: i32) -> Self {
        let clamped_w = width.max(32);
        let (taper, target_front, target_back) = Self::build_targets(clamped_w);
        let len = target_front.len();
        Self {
            width: clamped_w,
            taper,
            target_front,
            target_back,
            current_front: vec![0.0; len],
            current_back: vec![0.0; len],
            scratch: vec![0.0; len],
            puffs: Vec::with_capacity(MAX_PUFFS),
            reveal: 0.0,
            age: 0.0,
            rng: Lcg(0xBEEF_5A0F_0001 ^ (clamped_w as u64).wrapping_mul(131)),
        }
    }

    fn resample_vec(src: &[f64], new_len: usize) -> Vec<f64> {
        if new_len == 0 {
            return Vec::new();
        }
        if src.is_empty() {
            return vec![0.0; new_len];
        }
        if src.len() == 1 || new_len == 1 {
            return vec![src[0]; new_len];
        }
        let max_src = (src.len() - 1) as f64;
        let max_dst = (new_len - 1) as f64;
        (0..new_len)
            .map(|i| {
                let pos = (i as f64 / max_dst) * max_src;
                let lo = pos.floor() as usize;
                let hi = (lo + 1).min(src.len() - 1);
                let frac = pos - lo as f64;
                src[lo] + (src[hi] - src[lo]) * frac
            })
            .collect()
    }

    fn resize_preserving(&mut self, new_width: i32) {
        let clamped_w = new_width.max(32);
        let (taper, target_front, target_back) = Self::build_targets(clamped_w);
        let len = target_front.len();
        let mut next_front = Self::resample_vec(&self.current_front, len);
        let mut next_back = Self::resample_vec(&self.current_back, len);
        for i in 0..len {
            next_front[i] = next_front[i].clamp(0.0, target_front[i]);
            next_back[i] = next_back[i].clamp(0.0, target_back[i]);
        }
        self.width = clamped_w;
        self.taper = taper;
        self.target_front = target_front;
        self.target_back = target_back;
        self.current_front = next_front;
        self.current_back = next_back;
        self.scratch.resize(len, 0.0);
    }

    fn crest_height_at(&self, local_x: f64) -> f64 {
        if self.current_front.is_empty() {
            return 0.0;
        }
        let idx = ((local_x / BANK_STEP as f64).round() as isize)
            .clamp(0, (self.current_front.len() - 1) as isize) as usize;
        self.current_front[idx].max(self.current_back[idx] * 0.85)
    }

    fn deposit(&mut self, local_x: f64, flake_radius: f64, wind: f64) {
        let len = self.current_front.len();
        if len < 3 {
            return;
        }
        let center = local_x / BANK_STEP as f64;
        let radius_samples = ((12.0 + flake_radius * 5.0) / BANK_STEP as f64).clamp(5.0, 15.0);
        let amount = 0.22 + flake_radius * 0.24;
        let lo = (center - radius_samples).floor().max(0.0) as usize;
        let hi = (center + radius_samples).ceil().min((len - 1) as f64) as usize;

        for i in lo..=hi {
            let d = (i as f64 - center) / radius_samples;
            let falloff = (1.0 - d * d).max(0.0);
            let weight = falloff * falloff;
            let add = amount * weight * self.taper[i];
            self.current_front[i] = (self.current_front[i] + add).min(self.target_front[i]);
            self.current_back[i] =
                (self.current_back[i] + add * 0.92).min(self.target_back[i]);
        }

        // Spawn subtle settling frost puffs right where the snowflake landed.
        let crest = self.crest_height_at(local_x);
        let puff_count = if flake_radius >= 1.8 { 2 } else { 1 };
        for _ in 0..puff_count {
            if self.puffs.len() >= MAX_PUFFS {
                self.puffs.remove(0);
            }
            let spread = (self.rng.next_f64() - 0.5) * 14.0;
            self.puffs.push(LandingPuff {
                local_x: (local_x + (self.rng.next_f64() - 0.5) * 3.0)
                    .clamp(4.0, f64::from(self.width) - 4.0),
                offset_y: crest + 0.8,
                vx: spread + wind * 0.35,
                vy: 5.5 + self.rng.next_f64() * 6.5,
                r: 0.75 + flake_radius * 0.45 + self.rng.next_f64() * 0.5,
                age: 0.0,
                max_age: 0.36 + self.rng.next_f64() * 0.24,
                alpha: (0.45 + flake_radius * 0.12).min(0.78),
            });
        }
    }

    fn smooth_layer(values: &mut [f64], targets: &[f64], scratch: &mut [f64], blend: f64) {
        let len = values.len();
        if len < 3 {
            return;
        }
        scratch[0] = values[0];
        scratch[len - 1] = values[len - 1];
        for i in 1..(len - 1) {
            let avg = (values[i - 1] + values[i] * 2.0 + values[i + 1]) * 0.25;
            scratch[i] = (values[i] + (avg - values[i]) * blend).min(targets[i]);
        }
        values.copy_from_slice(&scratch[..len]);
    }

    fn step(&mut self, dt: f64, wind: f64) {
        self.age += dt;
        self.reveal = (self.reveal + dt * 2.2).min(1.0);

        // Smooth ambient snow build-up with subtle spatial phase so drifts grow organically,
        // while individual snowflake landings add local peaks on top.
        let len = self.current_front.len();
        let ambient_rate = 1.0 - (-0.28 * dt).exp();
        let progress = (self.age / 14.0).clamp(0.0, 1.0);
        let base_cap = 0.38 + 0.62 * progress;
        for i in 0..len {
            let phase = (i as f64 * 0.055 + self.age * 0.35).sin() * 0.08;
            let local_cap = (base_cap + phase).clamp(0.28, 1.0);
            let aim_front = self.target_front[i] * local_cap;
            let aim_back = self.target_back[i] * local_cap;
            if self.current_front[i] < aim_front {
                self.current_front[i] += (aim_front - self.current_front[i]) * ambient_rate;
            }
            if self.current_back[i] < aim_back {
                self.current_back[i] += (aim_back - self.current_back[i]) * ambient_rate;
            }
        }

        // Gentle neighbor diffusion keeps deposited snow smooth and sculptural.
        let diffuse = (dt * 3.8).clamp(0.0, 0.18);
        if diffuse > 0.001 {
            Self::smooth_layer(
                &mut self.current_front,
                &self.target_front,
                &mut self.scratch,
                diffuse,
            );
            Self::smooth_layer(
                &mut self.current_back,
                &self.target_back,
                &mut self.scratch,
                diffuse,
            );
        }

        // Advance landing puffs.
        let drag = (-dt * 2.8).exp();
        for puff in &mut self.puffs {
            puff.age += dt;
            puff.local_x += (puff.vx + wind * 0.25) * dt;
            puff.offset_y += puff.vy * dt;
            puff.vx *= drag;
            puff.vy *= drag;
            puff.r += dt * 1.4;
        }
        self.puffs.retain(|p| p.age < p.max_age);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        ctx: &CanvasRenderingContext2d,
        left: f64,
        top: f64,
        width: f64,
        light_theme: bool,
        t_sec: f64,
        wind_gust: f64,
    ) {
        let ease = 1.0 - (1.0 - self.reveal).powi(3);
        if ease <= 0.01 {
            return;
        }

        let step = BANK_STEP as f64;
        let base_y = top + 1.0;

        ctx.save();
        ctx.set_global_alpha(ease);

        // 1. Subtle recessed back-ridge drift with gentle living wind undulation.
        ctx.begin_path();
        ctx.move_to(left, base_y);
        for (i, &h) in self.current_back.iter().enumerate() {
            let x = left + ((i as f64) * step).min(width);
            let wave = (t_sec * 0.65 + (i as f64) * 0.045 - wind_gust * 0.03).sin()
                * 0.35
                * self.taper[i];
            let y = base_y - (h + wave).max(0.0);
            ctx.line_to(x, y);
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
        for (i, &h) in self.current_front.iter().enumerate() {
            let x = left + ((i as f64) * step).min(width);
            let wave = (t_sec * 0.52 + (i as f64) * 0.06).sin() * 0.22 * self.taper[i];
            ctx.line_to(x, base_y - (h + wave).max(0.0));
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
        for (i, &h) in self.current_front.iter().enumerate() {
            let x = left + ((i as f64) * step).min(width);
            let wave = (t_sec * 0.52 + (i as f64) * 0.06).sin() * 0.22 * self.taper[i];
            let y = base_y - (h + wave).max(0.0);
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

        // 4. Delicate contact shadow along the border's top edge.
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

        // 5. Subtle wind-skimming spindrift wisps drifting smoothly across the crest.
        let wisp_count = ((width / 260.0).round() as usize).clamp(2, 5);
        let span = (width - 36.0).max(20.0);
        let dir = if wind_gust >= 0.0 { 1.0 } else { -1.0 };
        for k in 0..wisp_count {
            let seed = k as f64;
            let speed = 14.0 + seed * 4.5 + wind_gust.abs() * 0.65;
            let raw = (t_sec * speed * dir + seed * 193.0).rem_euclid(span);
            let lx = 18.0 + raw;
            let crest = self.crest_height_at(lx);
            if crest < 1.5 {
                continue;
            }
            let edge_fade = (raw / 44.0).min((span - raw) / 44.0).clamp(0.0, 1.0);
            let wisp_alpha = (0.16 + 0.14 * (t_sec * 0.9 + seed * 2.1).sin().abs()) * edge_fade;
            let wisp_len = 16.0 + seed * 5.0;
            let x0 = left + lx;
            let y0 = base_y - crest - 1.2 - (t_sec * 1.4 + seed).sin().abs() * 1.4;
            ctx.begin_path();
            ctx.move_to(x0 - wisp_len * 0.5 * dir, y0 + 0.6);
            ctx.quadratic_curve_to(x0, y0 - 1.1, x0 + wisp_len * 0.5 * dir, y0);
            ctx.set_line_width(1.0);
            if light_theme {
                ctx.set_stroke_style_str(&format!("rgba(175, 200, 232, {wisp_alpha:.3})"));
            } else {
                ctx.set_stroke_style_str(&format!("rgba(240, 248, 255, {wisp_alpha:.3})"));
            }
            ctx.stroke();
        }

        // 6. Calm crystalline rim sparkles (slow 0.2-0.3 Hz shimmer, well under flash limits).
        let glint_count = ((width / 240.0).round() as usize).clamp(2, 5);
        for k in 0..glint_count {
            let frac = (k as f64 + 0.5) / glint_count as f64;
            let jitter = (hash1d(k as i32, 0x41C6) - 0.5) * 0.14;
            let lx = ((frac + jitter).clamp(0.08, 0.92)) * width;
            let crest = self.crest_height_at(lx);
            if crest < 2.0 {
                continue;
            }
            let wave = (t_sec * (0.55 + (k as f64) * 0.13) + (k as f64) * 2.3).sin();
            if wave <= 0.35 {
                continue;
            }
            let intensity = ((wave - 0.35) / 0.65).powi(2);
            let arm = 2.0 + intensity * 2.2;
            let gx = left + lx;
            let gy = base_y - crest;
            let a = intensity * if light_theme { 0.72 } else { 0.62 };
            ctx.set_stroke_style_str(&format!("rgba(255, 255, 255, {a:.3})"));
            ctx.set_line_width(0.8);
            ctx.begin_path();
            ctx.move_to(gx - arm, gy);
            ctx.line_to(gx + arm, gy);
            ctx.move_to(gx, gy - arm);
            ctx.line_to(gx, gy + arm);
            ctx.stroke();
        }

        // 7. Settling landing puffs when falling snowflakes touch the snowbank.
        if !self.puffs.is_empty() {
            let (pr, pg, pb) = if light_theme {
                (170, 198, 232)
            } else {
                (240, 248, 255)
            };
            for puff in &self.puffs {
                let life = (puff.age / puff.max_age).clamp(0.0, 1.0);
                let fade = (1.0 - life).powi(2);
                let a = puff.alpha * fade;
                if a <= 0.02 {
                    continue;
                }
                let px = left + puff.local_x.clamp(2.0, width - 2.0);
                let py = base_y - puff.offset_y;
                ctx.begin_path();
                let _ = ctx.arc(px, py, puff.r, 0.0, std::f64::consts::TAU);
                ctx.set_fill_style_str(&format!("rgba({pr},{pg},{pb},{a:.3})"));
                ctx.fill();
            }
        }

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

fn is_light_theme_active(win: &web_sys::Window, doc: &web_sys::Document) -> bool {
    let theme = doc
        .query_selector(".miiru-app[data-ak-theme]")
        .ok()
        .flatten()
        .and_then(|el| el.get_attribute("data-ak-theme"))
        .or_else(|| doc.body().and_then(|b| b.get_attribute("data-ak-theme")))
        .unwrap_or_default();
    match theme.as_str() {
        "light" | "catppuccin-latte" | "rose-pine-dawn" => true,
        "system" => win
            .match_media("(prefers-color-scheme: light)")
            .ok()
            .flatten()
            .is_some_and(|m| m.matches()),
        _ => false,
    }
}

fn is_nested_section(el: &Element) -> bool {
    if el.class_list().contains("ak-section")
        && el
            .parent_element()
            .and_then(|p| p.closest(".ak-section").ok().flatten())
            .is_some()
    {
        return true;
    }
    if el.class_list().contains("grammar-list")
        && el.closest(".grammar-section").ok().flatten().is_some()
    {
        return true;
    }
    false
}

/// Finds the single highest bordered element on the current active page (in document Y coordinates)
/// so the snowbank stays anchored to it while scrolling and never teleports onto lower panels.
fn scan_highest_border_element(win: &web_sys::Window, doc: &web_sys::Document) -> Option<Element> {
    if doc.fullscreen_element().is_some() {
        return None;
    }
    let scroll_y = win.scroll_y().unwrap_or(0.0);
    let nodes = doc.query_selector_all(BORDER_SELECTORS).ok()?;
    let mut elements = Vec::with_capacity(nodes.length() as usize);
    let mut candidates = Vec::with_capacity(nodes.length() as usize);

    for idx in 0..nodes.length() {
        let Some(node) = nodes.get(idx) else {
            continue;
        };
        let Ok(el) = node.dyn_into::<Element>() else {
            continue;
        };
        if el.closest("dialog").ok().flatten().is_some() || is_nested_section(&el) {
            continue;
        }
        let rect = el.get_bounding_client_rect();
        if rect.width() < MIN_BORDER_WIDTH || rect.height() < MIN_BORDER_HEIGHT {
            continue;
        }
        let is_player = el.class_list().contains("ak-player");
        candidates.push(BorderCandidate {
            doc_top: rect.top() + scroll_y,
            width: rect.width(),
            height: rect.height(),
            is_player,
        });
        elements.push(el);
    }

    pick_highest_border_index(&candidates).map(|i| elements.swap_remove(i))
}

fn scan_player_window_element(doc: &web_sys::Document) -> Option<Element> {
    let el = doc
        .query_selector(".miiru-main .ak-player:not([data-fullscreen])")
        .ok()
        .flatten()?;
    let rect = el.get_bounding_client_rect();
    if rect.width() >= 100.0 && rect.height() >= 80.0 {
        Some(el)
    } else {
        None
    }
}

fn measure_element(el: &Element, default_radius: f64) -> Option<RectBox> {
    if !el.is_connected() {
        return None;
    }
    let rect = el.get_bounding_client_rect();
    if rect.width() < 100.0 || rect.height() < MIN_BORDER_HEIGHT {
        return None;
    }
    Some(RectBox {
        left: rect.left(),
        top: rect.top(),
        width: rect.width(),
        height: rect.height(),
        radius: default_radius,
    })
}

/// Clips the canvas to the area strictly OUTSIDE `cutout` using standard non-zero winding
/// (clockwise viewport outer rect + counter-clockwise rounded inner cutout) so zero pixels of
/// falling snowflakes ever render over the video player window.
fn clip_outside_player(ctx: &CanvasRenderingContext2d, vw: f64, vh: f64, cutout: RectBox) {
    let pad = 0.5;
    let x = cutout.left - pad;
    let y = cutout.top - pad;
    let w = cutout.width + pad * 2.0;
    let h = cutout.height + pad * 2.0;
    let r = cutout.radius.clamp(0.0, (w * 0.5).min(h * 0.5));

    ctx.begin_path();
    // Outer viewport rectangle (clockwise).
    ctx.move_to(0.0, 0.0);
    ctx.line_to(vw, 0.0);
    ctx.line_to(vw, vh);
    ctx.line_to(0.0, vh);
    ctx.close_path();

    // Inner player window cutout (counter-clockwise).
    ctx.move_to(x + w - r, y);
    ctx.line_to(x + r, y);
    if r > 0.0 {
        ctx.quadratic_curve_to(x, y, x, y + r);
    }
    ctx.line_to(x, y + h - r);
    if r > 0.0 {
        ctx.quadratic_curve_to(x, y + h, x + r, y + h);
    }
    ctx.line_to(x + w - r, y + h);
    if r > 0.0 {
        ctx.quadratic_curve_to(x + w, y + h, x + w, y + h - r);
    }
    ctx.line_to(x + w, y + r);
    if r > 0.0 {
        ctx.quadratic_curve_to(x + w, y, x + w - r, y);
    }
    ctx.close_path();

    ctx.clip();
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

struct SnowRuntime {
    flakes: Vec<Snowflake>,
    bank: Option<SnowbankState>,
    border_el: Option<Element>,
    player_el: Option<Element>,
    light_theme: bool,
    last_ts: Option<f64>,
    last_dom_scan: f64,
    respawn_rng: Lcg,
}

impl SnowRuntime {
    fn new() -> Self {
        Self {
            flakes: Vec::new(),
            bank: None,
            border_el: None,
            player_el: None,
            light_theme: false,
            last_ts: None,
            last_dom_scan: -DOM_SCAN_INTERVAL_MS,
            respawn_rng: Lcg(0xC0FF_EE5A_0F12_2026),
        }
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
        let runtime = Rc::new(RefCell::new(SnowRuntime::new()));

        let resize_canvas = {
            let canvas = canvas.clone();
            let runtime = runtime.clone();
            move |w: &web_sys::Window| -> (f64, f64, f64) {
                let css_w = f64::from(canvas.client_width());
                let css_h = f64::from(canvas.client_height());
                let vw = if css_w >= 1.0 {
                    css_w
                } else {
                    w.inner_width()
                        .ok()
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1280.0)
                        .max(1.0)
                };
                let vh = if css_h >= 1.0 {
                    css_h
                } else {
                    w.inner_height()
                        .ok()
                        .and_then(|v| v.as_f64())
                        .unwrap_or(720.0)
                        .max(1.0)
                };
                let dpr = w.device_pixel_ratio().clamp(1.0, 2.0);
                let pw = (vw * dpr).round() as u32;
                let ph = (vh * dpr).round() as u32;
                let mut rt = runtime.borrow_mut();
                if canvas.width() != pw || canvas.height() != ph {
                    canvas.set_width(pw);
                    canvas.set_height(ph);
                    rt.flakes = spawn_flakes(vw, vh);
                } else if rt.flakes.is_empty() {
                    rt.flakes = spawn_flakes(vw, vh);
                }
                (vw, vh, dpr)
            }
        };

        let _ = resize_canvas(&win);

        let raf_cb: Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>> = Rc::new(RefCell::new(None));
        let raf_cb_inner = raf_cb.clone();
        let active_loop = active.clone();
        let raf_id_loop = raf_id.clone();
        let runtime_loop = runtime.clone();
        let canvas_loop: HtmlCanvasElement = canvas.clone();

        *raf_cb.borrow_mut() = Some(Closure::wrap(Box::new(move |ts: f64| {
            if !*active_loop.borrow() {
                return;
            }
            let Some(w) = web_sys::window() else {
                return;
            };
            let doc = w.document();
            let hidden = doc.as_ref().is_some_and(|d| d.hidden());

            let dt = {
                let mut rt = runtime_loop.borrow_mut();
                let delta = rt
                    .last_ts
                    .map_or(0.016, |p| ((ts - p) / 1000.0).clamp(0.0, 0.06));
                rt.last_ts = Some(ts);
                delta
            };

            if !hidden
                && let Some(doc) = doc.as_ref()
            {
                let (vw, vh, dpr) = resize_canvas(&w);
                if let Ok(Some(ctx_obj)) = canvas_loop.get_context("2d")
                    && let Ok(ctx) = ctx_obj.dyn_into::<CanvasRenderingContext2d>()
                {
                    let _ = ctx.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
                    ctx.clear_rect(0.0, 0.0, vw, vh);

                    // Completely pause snow drawing in fullscreen playback.
                    if doc.fullscreen_element().is_none() {
                        let mut rt = runtime_loop.borrow_mut();

                        let cached_border_lost = rt
                            .border_el
                            .as_ref()
                            .is_some_and(|el| measure_element(el, 12.0).is_none());
                        let cached_player_lost = rt
                            .player_el
                            .as_ref()
                            .is_some_and(|el| measure_element(el, 12.0).is_none());

                        if ts - rt.last_dom_scan >= DOM_SCAN_INTERVAL_MS
                            || cached_border_lost
                            || cached_player_lost
                        {
                            rt.last_dom_scan = ts;
                            rt.light_theme = is_light_theme_active(&w, doc);

                            let next_border = scan_highest_border_element(&w, doc);
                            let border_changed = rt.border_el != next_border;
                            if border_changed {
                                rt.border_el = next_border;
                                rt.bank = None;
                            }
                            rt.player_el = scan_player_window_element(doc);
                        }

                        let border_rect = rt
                            .border_el
                            .as_ref()
                            .and_then(|el| measure_element(el, 12.0));
                        let player_radius = if vw <= 820.0 { 6.0 } else { 12.0 };
                        let player_rect = rt
                            .player_el
                            .as_ref()
                            .and_then(|el| measure_element(el, player_radius));

                        let t_sec = ts * 0.001;
                        let wind_gust =
                            (t_sec * 0.23).sin() * 6.0 + (t_sec * 0.61).sin() * 3.0;

                        // Step snowbank state whenever a highest border exists on this page.
                        if let Some(br) = border_rect {
                            let quantized_w = ((br.width.round() as i32) / 4) * 4;
                            match rt.bank.as_mut() {
                                None => {
                                    rt.bank = Some(SnowbankState::new(quantized_w.max(32)));
                                }
                                Some(bank) if (bank.width - quantized_w).abs() > 4 => {
                                    bank.resize_preserving(quantized_w.max(32));
                                }
                                _ => {}
                            }
                            if let Some(bank) = rt.bank.as_mut() {
                                bank.step(dt, wind_gust);
                            }
                        }

                        // Advance snowflakes and trigger landings on the highest border / player top.
                        let border_visible = border_rect
                            .filter(|br| br.top > -32.0 && br.top < vh + 24.0);
                        let mut landings: Vec<(f64, f64)> = Vec::new();
                        let SnowRuntime {
                            flakes,
                            bank,
                            respawn_rng,
                            ..
                        } = &mut *rt;

                        for f in flakes.iter_mut() {
                            let prev_y = f.y;
                            let drift = (t_sec * 0.72 + f.phase_a).sin() * f.sway * 0.65
                                + (t_sec * 1.45 + f.phase_b).cos() * f.sway * 0.35;
                            f.y += f.vy * dt;
                            f.x += (f.vx + drift + wind_gust * (0.35 + f.depth * 0.65)) * dt;

                            // Landing check against the highest border snowbank crest.
                            let mut landed = false;
                            if let Some(br) = border_visible
                                && f.x >= br.left + 8.0
                                && f.x <= br.left + br.width - 8.0
                            {
                                let crest_h = bank
                                    .as_ref()
                                    .map_or(0.0, |b| b.crest_height_at(f.x - br.left));
                                let crest_y = br.top - crest_h;
                                if prev_y <= br.top + 2.0
                                    && f.y >= crest_y - 1.5
                                    && f.y <= br.top + 5.0
                                {
                                    // On the player window, EVERY flake touching the top border lands;
                                    // on normal pages, foreground/mid flakes settle on the border.
                                    let on_player_top = player_rect.is_some_and(|pr| {
                                        (pr.top - br.top).abs() < 4.0
                                            && f.x >= pr.left
                                            && f.x <= pr.left + pr.width
                                    });
                                    if on_player_top || f.depth > 0.32 {
                                        landings.push((f.x - br.left, f.r));
                                        landed = true;
                                    }
                                }
                            }

                            // Also catch any flake crossing the player top edge even if another
                            // border were above it, so snowflakes never fall into the player.
                            if !landed
                                && let Some(pr) = player_rect
                                && f.x >= pr.left - f.r
                                && f.x <= pr.left + pr.width + f.r
                                && prev_y <= pr.top + 2.0
                                && f.y >= pr.top - 2.0
                            {
                                landed = true;
                            }

                            if landed {
                                f.y = -f.r * 3.0 - respawn_rng.next_f64() * 18.0;
                                f.x = respawn_rng.next_f64() * vw;
                            } else if f.y - f.r > vh {
                                f.y = -f.r * 2.5;
                                f.x = respawn_rng.next_f64() * vw;
                            }

                            if f.x < -10.0 {
                                f.x = vw + 8.0;
                            } else if f.x > vw + 10.0 {
                                f.x = -8.0;
                            }
                        }

                        if let Some(bank) = rt.bank.as_mut() {
                            for (local_x, radius) in landings {
                                bank.deposit(local_x, radius, wind_gust);
                            }
                        }

                        let light = rt.light_theme;

                        // Draw the animated snowbank resting on top of the highest border
                        // (scrolls naturally off-screen with the element, zero teleporting).
                        if let (Some(br), Some(bank)) = (border_visible, rt.bank.as_ref()) {
                            bank.draw(&ctx, br.left, br.top, br.width, light, t_sec, wind_gust);
                        }

                        // Draw falling snowflakes, strictly clipped OUTSIDE the player window
                        // so no snowflake or bokeh glow ever overlaps video playback.
                        let (r, g, b) = if light {
                            (138, 168, 206)
                        } else {
                            (236, 245, 255)
                        };
                        if let Some(pr) = player_rect {
                            ctx.save();
                            clip_outside_player(&ctx, vw, vh, pr);
                        }
                        for f in &rt.flakes {
                            if let Some(pr) = player_rect
                                && point_fully_inside_rect(f.x, f.y, pr, f.r * 1.6)
                            {
                                continue;
                            }
                            let shimmer =
                                0.86 + 0.14 * (t_sec * f.twinkle + f.phase_b).sin();
                            draw_flake(
                                &ctx,
                                f,
                                r,
                                g,
                                b,
                                (f.alpha * shimmer).clamp(0.12, 0.92),
                            );
                        }
                        if player_rect.is_some() {
                            ctx.restore();
                        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highest_border_stays_pinned_across_scrolling_without_teleporting() {
        // Section 0 is at document Y = 80 (compact settings topbar, height 56px).
        // Section 1 is at document Y = 180 (tall settings body, height 400px).
        // Even when scrolled down 200px (viewport tops -120 and -20), doc_top is unchanged.
        let candidates = [
            BorderCandidate {
                doc_top: 80.0,
                width: 900.0,
                height: 56.0,
                is_player: false,
            },
            BorderCandidate {
                doc_top: 180.0,
                width: 700.0,
                height: 400.0,
                is_player: false,
            },
        ];
        assert_eq!(pick_highest_border_index(&candidates), Some(0));
    }

    #[test]
    fn highest_border_prefers_player_when_aligned_with_sidebar() {
        let candidates = [
            BorderCandidate {
                doc_top: 72.0,
                width: 340.0,
                height: 540.0,
                is_player: false,
            },
            BorderCandidate {
                doc_top: 73.0,
                width: 900.0,
                height: 540.0,
                is_player: true,
            },
        ];
        assert_eq!(pick_highest_border_index(&candidates), Some(1));
    }

    #[test]
    fn snowbank_animates_accumulation_deposits_and_resizes_smoothly() {
        let mut bank = SnowbankState::new(400);
        assert!(bank.current_front.iter().all(|&h| h == 0.0));
        assert_eq!(bank.reveal, 0.0);

        for _ in 0..30 {
            bank.step(0.05, 3.0);
        }
        assert!(bank.reveal >= 0.99);
        let mid_before = bank.crest_height_at(200.0);
        assert!(mid_before > 0.5, "snowbank should smoothly accumulate");

        bank.deposit(200.0, 2.5, 2.0);
        let mid_after = bank.crest_height_at(200.0);
        assert!(mid_after > mid_before, "landing flake should build local drift");
        assert!(!bank.puffs.is_empty(), "landing flake should spawn frost puffs");

        bank.resize_preserving(640);
        assert!(
            bank.crest_height_at(320.0) > 0.5,
            "resizing border must preserve accumulated snow instead of resetting"
        );

        // Puffs naturally fade out and retire.
        for _ in 0..40 {
            bank.step(0.05, 2.0);
        }
        assert!(bank.puffs.is_empty());
    }

    #[test]
    fn player_window_exclusion_blocks_interior_flakes() {
        let player = RectBox {
            left: 100.0,
            top: 80.0,
            width: 800.0,
            height: 450.0,
            radius: 12.0,
        };
        assert!(point_fully_inside_rect(500.0, 300.0, player, 3.0));
        assert!(!point_fully_inside_rect(40.0, 300.0, player, 3.0));
        assert!(!point_fully_inside_rect(500.0, 20.0, player, 3.0));
        assert!(!point_fully_inside_rect(500.0, 79.0, player, 3.0));
    }
}
