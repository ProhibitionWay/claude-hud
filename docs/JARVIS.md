# Jarvis, the figure of the J.A.R.V.I.S look

A 3D model, made with "Asset generation", that hangs in a ring like a gyroscope. Both are drawn from a sheet (`crates/claude-looks/src/jarvis.jpg`, 2048 x 2560): 64 views of
him (8 x 8 pictures of 256 pixels, each turned by 5.6 degrees more), below them the ring from the front (512 pixels). So he turns in 3D on the PC and the phone without a
3D engine or a new package. The state is told by the 48 lights **in** that ring (`jarvis::lights`), in the colour of the look; owner, 2026-12-29: no flat shapes around him.

- The sheet is **light on black**: it is only added to what is behind it (alpha 0). Each view must be black at its edge (test `the_model_of_jarvis_is_light…`).
- `jarvis::draw` puts him and the ring in `Drawing::model` (two views that fade into each other, whole or in pieces) and the lights in `mesh`.
- PC: `load_jarvis` in `app.rs` reads the sheet on a thread, as large as it is on screen; until then `jarvis::core` stands in for him.
- Phone: `phone_sheet` gives it to `readJarvis` in `look.dart`; the model is the first part of what `written` in `claude-phone/src/picture.rs` gives.
- "Jarvis in 3D" (Settings > Theme, in both apps, each for itself) switches back to the drawn one, `flat.rs`: `theme::flat`, on the phone `flatJarvis`.
- **Another model:** render a new sheet of the same kind and replace the file. On the owner's PC: `jarvis-model/` (not in git) holds the model, and `python sheet.py`
  renders it with three.js in a hidden Edge.
- The start (`intro.rs`) and the icons still show the drawn core.
