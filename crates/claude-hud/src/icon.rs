//! The app's picture: a ring that powers a core. Drawn by code; `build.rs` uses this file too, for the exe.

/// `size` x `size` pixels, RGBA.
pub fn rgba(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let half = size as f32 / 2.0;
    // Small icons need thicker lines and fewer parts to stay readable.
    let parts = if size < 32 { 6.0 } else { 10.0 };
    let soft = 1.0 / half;
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = ((x as f32 + 0.5 - half) / half, (y as f32 + 0.5 - half) / half);
            let r = dx.hypot(dy);
            // 1 inside, 0 outside, soft at the edge.
            let band = |from: f32, to: f32| {
                let side = |d: f32| (d / soft + 0.5).clamp(0.0, 1.0);
                side(r - from) * side(to - r)
            };
            let turn = dy.atan2(dx) / std::f32::consts::TAU + 0.5;
            let place = (turn * parts).fract();
            let gap = ((0.5 - (place - 0.5).abs() - 0.09) * r * 6.0 / parts / soft + 0.5).clamp(0.0, 1.0);
            let light = [
                (band(-1.0, 0.98), [8.0, 20.0, 30.0]),
                (band(0.84, 0.95), [80.0, 215.0, 255.0]),
                (band(0.50, 0.74) * gap, [40.0, 150.0, 195.0]),
                (band(-1.0, 0.36), [80.0, 215.0, 255.0]),
                (band(-1.0, 0.24), [235.0, 252.0, 255.0]),
            ];
            let mut color = [0.0; 3];
            for (much, c) in light {
                for (old, new) in color.iter_mut().zip(c) {
                    *old += (new - *old) * much;
                }
            }
            out.extend(color.map(|c| c as u8));
            out.push((light[0].0 * 255.0) as u8);
        }
    }
    out
}
