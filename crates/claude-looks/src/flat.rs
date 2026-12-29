//! Jarvis without his model, for who likes him better as clean shapes ("Jarvis in 3D" is off): a small orb of light.

use crate::{
    jarvis::{Mood, REST, ROUND, TAIL, comet, core, lid, look},
    theme,
    vector::{Drawing, on_circle},
};
use egui::{Color32, Pos2, vec2};

/// How big the eye is that waits for an answer.
const IRIS: f32 = 0.36;

/// The outer ring at rest: a thin line, and marks as on a dial.
fn dial(d: &mut Drawing, middle: Pos2, size: f32, color: Color32) {
    d.ring(middle, size * 0.97, size * 0.02, color.gamma_multiply(0.55));
    for n in 0..48 {
        let (turn, long) = (n as f32 / 48.0, if n % 4 == 0 { 0.075 } else { 0.035 });
        let ends = (on_circle(middle, size * 0.93, turn), on_circle(middle, size * (0.93 - long), turn));
        let color = color.gamma_multiply(if n % 4 == 0 { 0.6 } else { 0.35 });
        d.line(ends, size * 0.016, (color, color));
    }
}

/// The picture at `t` seconds.
pub fn draw(mood: Mood, t: f32, orb: egui::Rect, pixels_per_point: f32) -> Drawing {
    let mut drawing = Drawing::new(pixels_per_point);
    let d = &mut drawing;
    // Within the place there is a little room for the light around it.
    let (m, size) = (orb.center(), orb.width() / 2.0 * 0.99);
    let (color, eye) = (mood.color(), if mood == Mood::Offline { mood.color() } else { theme::eye() });
    let lit = |strength: f32| color.gamma_multiply(strength);
    let wave = |speed: f32| 0.5 + 0.5 * (t * speed).sin();
    let part = |from: f32, to: f32| (size * from, size * to);
    let edge = (m, size * 0.95, size * 0.06);
    let thin = |d: &mut Drawing, strength: f32| d.ring(m, size * 0.97, size * 0.02, lit(strength));
    // What many have in common, at rest.
    let rest = |d: &mut Drawing| {
        dial(d, m, size, color);
        d.ring(m, size * 0.58, size * 0.05, lit(0.3));
        core(d, m, size, 0.85, eye);
    };
    match mood {
        Mood::Offline => {
            dial(d, m, size, lit(0.7));
            d.ring(m, size * 0.58, size * 0.05, lit(0.2));
            d.ring(m, size * 0.24, size * 0.03, lit(0.6));
            d.disc(m, size * 0.2, lit(0.25));
        }
        Mood::Idle => {
            rest(d);
            let round = (t % REST) / ROUND;
            if round < 1.0 + TAIL {
                comet(d, edge, round, TAIL, 0.0, color);
            }
        }
        // At rest, with one small moon.
        Mood::Background => {
            rest(d);
            let at = t * 0.2;
            comet(d, edge, at, 0.2, at - 1.0, color);
            let moon = on_circle(m, size * 0.93, at);
            d.glow(moon, size * 0.2, color, 0.6);
            d.disc(moon, size * 0.07, color);
        }
        // Three lights chase each other.
        Mood::Waiting => {
            thin(d, 0.35);
            d.ring(m, size * 0.58, size * 0.05, lit(0.3));
            for n in 0..3 {
                let at = t * 0.5 + n as f32 / 3.0;
                comet(d, edge, at, 0.22, at - 1.0, color);
            }
            core(d, m, size, 0.6 + 0.4 * wave(3.0), eye);
        }
        // Two broken rings turn against each other.
        Mood::Thinking => {
            d.ring(m, size * 0.95, size * 0.015, lit(0.25));
            d.ring(m, size * 0.58, size * 0.015, lit(0.25));
            for n in 0..5 {
                let from = (n as f32 + t * 0.7) / 5.0;
                d.arc(m, part(0.89, 1.0), (from, from + 0.62 / 5.0), |_| lit(0.9));
            }
            for n in 0..3 {
                let from = (n as f32 - t * 0.9) / 3.0;
                d.arc(m, part(0.52, 0.64), (from, from + 0.2), |_| lit(0.65));
            }
            core(d, m, size, 0.55 + 0.45 * wave(4.0), eye);
        }
        // The wave of a voice.
        Mood::Writing => {
            thin(d, 0.5);
            for n in -10..=10_i32 {
                let dx = n as f32 * 0.08;
                let x = dx * 12.5 + 12.0;
                let loud = ((x * 0.9 + t * 7.0).sin() * (x * 0.37 - t * 3.3).sin()).abs();
                let round = (0.86_f32.powi(2) - dx * dx).max(0.0).sqrt();
                let high = ((0.1 + 0.75 * loud) * (1.0 - dx * dx)).min(round);
                // Not behind the core.
                let hole = (0.32_f32.powi(2) - dx * dx).max(0.0).sqrt();
                for sign in [-1.0, 1.0] {
                    let at = |dy: f32| m + vec2(dx, sign * dy) * size;
                    if high > hole {
                        d.line((at(hole), at(high)), size * 0.036, (lit(0.95), lit(0.4)));
                    }
                }
            }
            core(d, m, size, 0.6 + 0.4 * wave(7.0), eye);
        }
        // A radar.
        Mood::Reading => {
            thin(d, 0.55);
            d.ring(m, size * 0.62, size * 0.012, lit(0.3));
            let at = t * 0.45;
            let fade = |turn: f32| (1.0 - (at - turn) / 0.32).clamp(0.0, 1.0);
            d.arc(m, part(0.27, 0.95), (at - 0.32, at), |turn| lit(0.55 * fade(turn).powf(1.5)));
            let color = lit(1.0);
            d.line((on_circle(m, size * 0.27, at), on_circle(m, size * 0.98, at)), size * 0.035, (color, color));
            core(d, m, size, 0.8, eye);
        }
        // A line goes down and leaves something new behind.
        Mood::Editing => {
            thin(d, 0.5);
            let line = (t * 0.55).fract() * 2.6 - 1.3;
            for n in -5..=5_i32 {
                let dy = n as f32 * 0.145;
                if dy > line {
                    break;
                }
                // Words of a text, as long as there is room beside the core.
                let half = (0.82_f32.powi(2) - dy * dy).max(0.0).sqrt();
                let hole = (0.36_f32.powi(2) - dy * dy).max(0.0).sqrt();
                let new = 0.45 + 0.5 * (1.0 - (line - dy) / 0.4).max(0.0);
                let (mut x, mut word) = (-half, (n + 5) as usize);
                while x < half {
                    let end = (x + [0.3, 0.16, 0.42, 0.22, 0.12][word % 5]).min(half);
                    for (from, to) in [(x, end.min(-hole)), (x.max(hole), end)] {
                        if to - from > 0.06 && (hole > 0.0 || from == x) {
                            let ends = (m + vec2(from, dy) * size, m + vec2(to, dy) * size);
                            d.line(ends, size * 0.045, (lit(new), lit(new)));
                        }
                    }
                    (x, word) = (end + 0.08, word + 1);
                }
            }
            core(d, m, size, 0.8, eye);
            let half = (1.0 - line * line).max(0.0).sqrt();
            if half > 0.05 {
                let ends = (m + vec2(-half, line) * size, m + vec2(half, line) * size);
                d.line_halo(ends, size * 0.34, lit(0.5));
                d.line(ends, size * 0.045, (color, color));
            }
        }
        // Rings go out from the core.
        Mood::Running => {
            for n in 0..3 {
                let r = ((t * 1.3).fract() + n as f32) / 2.0;
                let strength = ((r - 0.27) / 0.12).clamp(0.0, 1.0) * ((1.03 - r) / 0.2).clamp(0.0, 1.0);
                if strength > 0.0 {
                    d.halo(m, size * r, size * 0.3, (0.0, 1.0), |_| lit(0.4 * strength));
                    d.ring(m, size * r, size * 0.06, lit((1.0 - 0.4 * r) * strength));
                }
            }
            core(d, m, size, 1.0, eye);
        }
        // Small ones around the big one.
        Mood::Agents => {
            d.ring(m, size * 0.72, size * 0.02, lit(0.4));
            for n in 0..4 {
                let at = on_circle(m, size * 0.72, n as f32 / 4.0 + t * 0.16);
                d.glow(at, size * 0.34, color, 0.4);
                d.disc(at, size * 0.13, color);
                d.glow(at, size * 0.1, Color32::WHITE, 0.6);
            }
            core(d, m, size, 0.5 + 0.5 * wave(3.0), eye);
        }
        // A gear.
        Mood::Working => {
            d.arc(m, part(0.52, 0.74), (0.0, 1.0), |_| lit(0.45));
            d.ring(m, size * 0.74, size * 0.03, lit(0.8));
            for n in 0..8 {
                let from = (n as f32 + t * 0.8) / 8.0;
                d.arc(m, part(0.76, 0.98), (from, from + 0.0625), |_| lit(0.8));
            }
            core(d, m, size, 0.8, eye);
        }
        // Everything goes in.
        Mood::Compacting => {
            for n in 0..3 {
                let r = (n as f32 + 1.0 - (t * 1.1).fract()) / 2.0;
                let strength = ((r - 0.27) / 0.08).clamp(0.0, 1.0) * ((1.03 - r) / 0.12).clamp(0.0, 1.0);
                // Broken, and it turns as it goes in.
                for k in 0..12 {
                    let from = k as f32 / 12.0 + (1.0 - r) * 0.25;
                    if strength > 0.0 {
                        let wide = 0.05 + 0.04 * r;
                        let ring = part(r - wide / 2.0, r + wide / 2.0);
                        d.arc(m, ring, (from, from + 0.05), |_| lit((1.15 - 0.7 * r).min(1.0) * strength));
                    }
                }
            }
            core(d, m, size, 0.6 + 0.4 * wave(7.0), eye);
        }
        // A bad picture: other pieces are missing each time.
        Mood::Retrying => {
            let step = (t * 6.0) as u32;
            let noise = |n: u32| ((n * 73 + step * 28_300).wrapping_mul(2_654_435_769) >> 12) % 100;
            for n in 0..24 {
                let turns = (n as f32 / 24.0, (n as f32 + 0.86) / 24.0);
                for (k, r, wide, strength) in [(0, 0.95, 0.045, 0.55), (31, 0.58, 0.06, 0.4)] {
                    let (r, wide, strength) = match noise(n + k) {
                        0..30 => continue,
                        30..45 => (r - 0.05, 0.09, 1.0),
                        _ => (r, wide, strength),
                    };
                    d.arc(m, part(r - wide / 2.0, r + wide / 2.0), turns, |_| lit(strength));
                }
            }
            let (off, weak) = match noise(77) {
                0..25 => (-0.06, 0.45),
                25..50 => (0.06, 0.7),
                _ => (0.0, 0.85),
            };
            core(d, m + vec2(off * size, 0.0), size, weak, eye);
        }
        // An eye that looks at the owner, blinks, and glances at the question.
        Mood::Asking => {
            let (open, side) = look(t);
            let across = |from: f32, to: f32| (0..=48).map(move |n| from + (to - from) * n as f32 / 48.0);
            let lids = |dx: f32| lid(dx, open);
            let within = |middle: f32, r: f32| {
                // Closer together at the sides, where it is steep.
                across(0.0, std::f32::consts::PI).map(move |turn| {
                    let dx = middle - r * turn.cos();
                    let half = (r * r - (dx - middle).powi(2)).max(0.0).sqrt().min(lids(dx)) * size;
                    (m.x + dx * size, m.y - half, m.y + half)
                })
            };
            d.between(within(0.0, 1.0), lit(0.1));
            d.between(within(side, IRIS), eye.gamma_multiply(0.55));
            d.between(within(side, IRIS * 0.78), eye.gamma_multiply(0.6));
            d.between(within(side, 0.14), eye.lerp_to_gamma(Color32::WHITE, 0.8));
            for sign in [-1.0, 1.0] {
                let line = |dx: f32| m + vec2(dx, sign * lids(dx)) * size;
                let lid: Vec<Pos2> = across(-1.0, 1.0).map(line).collect();
                d.curve(&lid, size * 0.055, color);
            }
        }
        // A clock.
        Mood::Limit => {
            let at = t / 12.0;
            dial(d, m, size, lit(0.8));
            d.arc(m, part(0.92, 1.0), (0.0, at.fract()), |_| lit(0.85));
            d.arc(m, part(0.27, 0.7), (at - 0.06, at), |turn| lit(0.4 * (1.0 - (at - turn) / 0.06).clamp(0.0, 1.0)));
            let hand = (on_circle(m, size * 0.27, at), on_circle(m, size * 0.76, at));
            d.line(hand, size * 0.05, (color, color));
            core(d, m, size, 0.8, eye);
        }
    }
    drawing
}
