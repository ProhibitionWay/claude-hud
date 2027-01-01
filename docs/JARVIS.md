# Jarvis, the figure of the J.A.R.V.I.S look

`crates/claude-looks/src/hologram.rs`: light in space, calculated for each picture, on the PC and the phone. No model file, no 3D engine, no package.

- Owner, 2026-12-29: computer-like as in the film; each ring turns on its own axis, not all the same way; no flat ring around him, but a shell as of a Dyson sphere, not all the
  way round, that one sees through, with a movement of its own for each action.
- `Him`: the knot, two sweeps, three rings of circuit pieces, a piece of a ladder, lines of data. `plates`: the shell (`solid::shell`, 92 plates); each state says for each plate
  whether it is there, how bright and how far out (`plate_look`), and how far it has gone from its place (`gone`). `solid.rs`: turning (`Pose`), perspective and depth (`Space`). All light only adds to what is behind it.
- From state to state (`Life`, one for each window; on the phone one for each `Figure`): one figure, no fading between two. The rings keep their angle and come to their new speed;
  the old movement of the plates goes on under the new one until that covers it (`TURNS` 1.4 s, `LIGHTS` 0.7 s), also when states change quickly. So a movement starts at 0 with
  its state (`gone` must give 0 at 0). `draw` is a picture without a past, for tests.
- At rest he turns at 20 pictures a second, and not at all while the window is not in front.
- About 13,000 points a picture; the phone takes at most 65,535.
- "Jarvis in 3D" (Settings > Theme, in both apps, each for itself) switches back to the drawn one, `jarvis::draw`: `theme::flat`, on the phone `flatJarvis`.
- Tried and dropped the same day: a generated mesh, drawn from a sheet of 64 views. It turned as one piece, and the 3D generator makes no bones or separate parts.
- The start (owner, 2026-12-31): `hologram::start` powers him up from the core outwards, the shell flies in from below, and `intro.rs` draws him into his place, where
  `Life` begins exactly where the start ends (test `he_arrives_as_he_is_in_his_place`). Flat Jarvis keeps the ring; the icons still show the drawn core.

## Clawd in 3D

- Owner, 2026-12-31: the same movements, in 3D drawn by code, with a switch "Clawd in 3D", on at first. Owner saw the preview and wanted him turned more.
- `clawd::solid` gives the blocks of the flat one a depth, so a change of a pose counts for both. `boxes.rs` draws them: bevelled, lit, sorted back to front (no depth
  buffer), soft edges between the sides and around. `theme::flat_clawd`; on the phone the look is sent as `blocks`.
- Previews without a window: `cargo run --release --example preview -p claude-looks -- states|clawd|jarvis <folder>` writes 30 PNGs a second.
