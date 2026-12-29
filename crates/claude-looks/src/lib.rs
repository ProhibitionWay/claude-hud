//! The looks of Claude HUD, for the desktop and the phone.

pub mod clawd;
pub mod face;
pub mod flat;
pub mod icon;
pub mod jarvis;
pub mod season;
pub mod theme;
pub mod vector;

use egui::{Color32, Mesh, Rect, Vec2};
use theme::Look;

/// A character that `clawd` shows beside itself: its middle and its colour.
pub type Sign = (egui::Pos2, &'static str, Color32);

/// What `figure` gives, from the back to the front.
#[derive(PartialEq)]
pub struct Picture {
    /// Drawn with `jarvis::SHEET`. Empty for the others.
    pub model: Mesh,
    pub mesh: Mesh,
    pub signs: Vec<Sign>,
}

/// Who shows what Claude does, in this look, at `t` seconds and in a square of this size. For what draws without egui.
pub fn figure(look: Look, mood: jarvis::Mood, t: f32, size: f32, pixels_per_point: f32) -> Picture {
    theme::set(look);
    let place = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(size));
    let drawn = match look {
        Look::Jarvis if theme::flat() => flat::draw(mood, t, place, pixels_per_point),
        Look::Jarvis => jarvis::draw(mood, t, place, pixels_per_point),
        Look::Night => face::draw(mood, t, place, pixels_per_point),
        Look::Terminal => {
            let (mesh, signs) = clawd::picture(mood, t, place, pixels_per_point);
            return Picture { model: Mesh::default(), mesh, signs };
        }
    };
    Picture { model: drawn.model, mesh: drawn.mesh, signs: Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_look_draws_every_state_and_moves() {
        for (look, _, _) in Look::ALL {
            for mood in jarvis::Mood::ALL {
                let points = |t| figure(look, mood, t, 116.0, 3.0);
                let Picture { mesh, model, .. } = points(1.0);
                assert_eq!(model.is_empty(), look != Look::Jarvis);
                assert!(
                    model.is_valid()
                        && model
                            .vertices
                            .iter()
                            .all(|v| (0.0..=1.0).contains(&v.uv.x) && (0.0..=1.0).contains(&v.uv.y))
                );
                assert!(!mesh.vertices.is_empty() && mesh.is_valid(), "{look:?} {mood:?}");
                assert!(mesh.vertices.len() < 65_536, "one part is enough for the phone");
                // At rest and off, little or nothing moves.
                if !matches!(mood, jarvis::Mood::Idle | jarvis::Mood::Offline) {
                    let moves = (1..12).any(|n| points(1.0 + n as f32 * 0.3) != points(1.0));
                    assert!(moves, "{look:?} {mood:?}");
                }
            }
        }
    }
}
