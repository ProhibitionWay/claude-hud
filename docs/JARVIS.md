# Jarvis, the figure of the J.A.R.V.I.S look

`crates/claude-looks/src/hologram.rs`: light in space, calculated for each picture, on the PC and the phone. No model file, no 3D engine, no package.

- Owner, 2026-12-29: computer-like as in the film; each ring turns on its own axis, not all the same way; no flat ring around him, but a shell as of a Dyson sphere, not all the
  way round, that one sees through, with a movement of its own for each action.
- `Him`: the knot, two sweeps, three rings of circuit pieces, a piece of a ladder, lines of data. `plates`: the shell (`solid::shell`, 92 plates); each state says for each plate
  whether it is there, how bright and how far out. `solid.rs`: turning (`Pose`), perspective and depth (`Space`). All light only adds to what is behind it.
- At rest he turns at 20 pictures a second, and not at all while the window is not in front.
- About 13,000 points a picture; the phone takes at most 65,535.
- "Jarvis in 3D" (Settings > Theme, in both apps, each for itself) switches back to the drawn one, `jarvis::draw`: `theme::flat`, on the phone `flatJarvis`.
- Tried and dropped the same day: a generated mesh, drawn from a sheet of 64 views. It turned as one piece, and the 3D generator makes no bones or separate parts.
- The start (`intro.rs`) and the icons still show the drawn core.
