# Making assets: pictures, videos, 3D models, sounds (asked for by the owner, 2026-12-27)

**Off at first, always.** Nothing is downloaded, installed or started before the owner switches it on in the settings and starts the setup
there. The owner's laptop is not for running the models: here only the concept is built.

## Built: which models fit this PC (`crates/claude-media/src/assets/`)

- `hardware.rs` asks Windows for processor (cores, fast cores, threads, AVX2), memory, graphics cards with their own memory (DXGI) and built-in
  drives (free, SSD or not). `cards.rs`: which cards the engine runs on and how fast they are, by name. `models.rs`: the models with files,
  sizes, SHA-256, needs and licence. `pick.rs`: the best of each kind that fits, and why not a better one.
- No tokens, no internet. By hand: `claude-hud --hardware`.
- **Cards:** NVIDIA from GTX 16 / RTX 20 on; AMD RX 6000, 7000, 9000, their PRO cards, Ryzen AI 300 and AI Max; Intel Arc. An unknown newer card
  gets its speed by its memory. AMD on Windows needs Windows 11 (the setup has to check it).
- **Memory of a card** is compared with 93% of what the table says and that of the PC with 85%: 8 GB on the box are 7.8 for Windows.
- **Full drive:** 20 GB stay free, 15 GB are for the engine. If all does not fit, the largest model gives way to the next smaller one.
- Without a card: only sounds, from 6 fast cores on.
- **Engine: ComfyUI**, since it alone has all five kinds, on NVIDIA, AMD and Intel, as a portable folder that needs no Python of the owner.
- A change of the table: the best of a kind first; then `cargo test -p claude-media --test assets -- --ignored` compares it with Hugging Face.

**Licences** (owner, 2026-12-27): Stable Audio 3 stays, though it is free only below $1M a year. The settings show each `Terms::Condition` before anything is installed.

**3D: Pixal3D, not TRELLIS.2** (owner, 2026-12-27; OmicronVega's side found TRELLIS poor). It keeps more detail and is faster in the one hands-on test found
(dev.to/furkangozukara, one picture, RTX 5090), but can invent things on the unseen back. It is built on TRELLIS.2, so its raw meshes need the same
clean-up. In ComfyUI both share one workflow with a switch. Hunyuan3D 2.1 is out: its licence leaves out regions.

**Not proven:** no model was ever run. `Basis::Estimate` marks needs worked out from file sizes, `Basis::Stated` those of the makers. Pixal3D on
AMD was tried by nobody we know of; for TRELLIS.2, on which it is built, users report it. Which ACE-Step text models a workflow needs has to be seen with the workflow.

## Built: the page in the settings (`crates/claude-hud/src/assets.rs`)

"Asset generation" under Global settings: one switch, off at first (`make_assets`). Off: not even the hardware is looked at. On: this PC, the best
model of each kind, licenses with a condition, why not a better one, and the size. The switch installs nothing, and Claude gets no tool from it yet.

## Built: the setup (`crates/claude-hud/src/assets/get.rs`)

- **Only from the button** "Set up...", which first names size, folder and all licenses, and has to be agreed to. The switch alone downloads nothing.
- Gets ComfyUI portable for the maker of the card (`models.rs`, `engine`: version, size, SHA-256 pinned; AMD needs Windows 11), then the models, small
  ones first. Folder: `%LOCALAPPDATA%\claude-hud\assets`, or `X:\Claude HUD assets` on another drive; kept as `assets_folder`.
- With Windows' own `curl.exe` (goes on where it stopped) and `tar.exe` (reads `.7z`). A file has the ending `.part` until its SHA-256 is right.
  `claude-hud-assets.json` in the folder says what is ours and finished; `setup.lock` keeps a second window out.
- Models are in `models\`, beside ComfyUI, told to it by `extra_model_paths.yaml`: a newer ComfyUI does not need them again.
- "Remove all of it..." deletes only what is on that list, and ComfyUI's folder whole. Files of others stay.
- While it downloads, the app does not restart by itself. Closing the app stops it; "Continue the setup..." goes on.
- Tests use small files and a small server of their own; in a test the real ones can't be loaded.
- **Not tried:** the real package of ComfyUI with `tar.exe` (large dictionary), and starting it. Not on the owner's laptop (metered Wi-Fi, 2026-12-28): on another PC.
- The question always names mobile data, and warns if Windows calls the connection metered (`hardware.rs`, `metered`). Windows often does not know:
  the owner's metered Wi-Fi was "Unrestricted".

## What others do, for the next steps (looked up 2026-12-27)

- One engine with an MCP server and a skill: Claude calls "make a picture", never writes ComfyUI graphs itself; the workflows are fixed files with
  a few values to fill in (`Comfy-Org/comfy-skills`, `2233admin/comfyui-mcp`).
- 3D: words, then a concept picture, then the mesh, then a check of the mesh (shattered parts, spikes, flat sheets, too many triangles) with a
  retry, then a picture of it for Claude to look at (`Noamcelermajer/comfyui-text-to-3d-mcp`, MIT). Video too starts from a picture.
- Triangles by use there: a prop 800 / 3,000 / 8,000, a character 4,000 / 12,000.

## Decided by the owner (2026-12-28)

- **Projects:** off in each one, also after the setup; switched on under Project settings. Only then Claude gets the tools and a short text on how to use them.
- **Not by itself:** Claude suggests an asset that is missing and waits for a yes. What the owner asks for is made at once.
- No command to learn: the owner asks in the chat. The file goes into the project and shows in the panel at the right.

## Next

1. Start and stop ComfyUI from the app, only while it is needed (`--listen 127.0.0.1`, a free port).
2. The tools for Claude, only in projects where it is on (as `code` is only there in Unreal projects), and the workflows as fixed files.
3. To be tried on a PC that may run models, NVIDIA and AMD.
4. Later, on strong PCs: Direct3D-V3 (MIT) sharpens a finished mesh but takes its texture away, so a texture model has to follow:
   GameAsset-Tex-4B (Apache 2.0, names only NVIDIA from 12 GB).

## Being built: workflows and tools (owner, 2026-12-28)

**Goal:** finish engine, workflows, tools for Claude and the switch per project; push it to a separate GitHub repo **`claude-hud-ag`** (the owner's
name for it; a repo can't be forked into the same account, and `gh` is not on the laptop, so the owner has to create it empty or sign in). The
owner then tests real generation on their desktop through Claude there. Nothing is run on the laptop, no larger downloads (metered Wi-Fi).

- The makers' own workflows (`Comfy-Org/workflow_templates`) and the node sources of ComfyUI v0.50.0 are in `%LOCALAPPDATA%\claude-hud-work\wf`
  (`conv.pl <file>.json` prints one readable; `src\` has the Python). Take node names and values from there.
- Templates: `image_z_image_turbo_int8` (KSampler 8 steps, cfg 1, res_multistep/simple, AuraFlow shift 3, CLIP type lumina2), `image_qwen_Image_2512`
  (50 steps, cfg 4, euler/simple, shift 3.1, 1328 x 1328, type qwen_image), `video_wan2_2_5B_ti2v` (20, cfg 5, uni_pc, shift 8, 1280 x 704, 121 frames, 24 fps),
  `text_to_video_wan` (1.3B: 30, cfg 6, 832 x 480, 16 fps), `video_wan2_2_14B_i2v` (two KSamplerAdvanced, 4 steps with the fast LoRAs, cfg 1, shift 5),
  `3d_pixal3d_trellis2_image_to_model`, `audio_stable_audio_3_medium` (8 steps, cfg 1, lcm; without its prompt writer Qwen 3.5),
  `audio_ace_step_1_5_split` (8 steps, shift 3), `audio_ace_step1_5_xl_turbo`, `..._xl_sft` (50 steps, cfg 7). The XL templates use the 4B text model.
- Open: ACE-Step with only the 0.6B text model. `ace15.py` falls back to `qwen3_06b` for the audio codes; which loader takes one file, or
  `generate_audio_codes: false`, has to be looked up (`comfy/sd.py` from 2309, `nodes_ace.py`).
- Wanted: `claude-hud --check-assets`: starts ComfyUI and compares every workflow with its `/object_info`, without making anything. The first thing to run
  on the desktop.
