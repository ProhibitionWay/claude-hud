//! The app's picture: a ring that powers a core. Drawn by code; `build.rs` uses this file too, for the exe.

/// The core.
pub const EYE: [u8; 3] = [255, 130, 35];

/// `size` x `size` pixels, RGBA.
pub fn rgba(size: u32) -> Vec<u8> {
    drawn(size, true)
}

/// `open`: false is for the icon by the clock while the app is closed; then only the eye is lit.
pub fn drawn(size: u32, open: bool) -> Vec<u8> {
    let (ring, part) =
        if open { ([80.0, 215.0, 255.0], [40.0, 150.0, 195.0]) } else { ([120.0; 3], [70.0, 75.0, 80.0]) };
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
                (band(0.84, 0.95), ring),
                (band(0.50, 0.74) * gap, part),
                (band(-1.0, 0.36), EYE.map(f32::from)),
                (band(-1.0, 0.15), [255.0, 205.0, 140.0]),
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
