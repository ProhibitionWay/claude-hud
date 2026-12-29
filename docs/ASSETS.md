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

**Not proven:** `Basis::Estimate` marks needs worked out from file sizes, `Basis::Stated` those of the makers.

**Tried 2026-12-28** on an RX 9070 XT (16 GB), 64 GB, ComfyUI 0.50.0, one at a time by `--make-asset` (time with the start of ComfyUI; 1.4 GB in use before):

| Model | Made | Time | Peak | Result |
|---|---|---|---|---|
| Z-Image Turbo | 1024x1024 | 71 s | 15.2 GB | good |
| Stable Audio 3 medium | 6 s | 17 s | 6.9 GB | good (the owner listened) |
| ACE-Step 1.5 XL Turbo | 25 s | 29 s | 15.3 GB | good (the owner listened) |
| Wan 2.2 14B (fp8) | 3 s, 624x624, from a picture | 255 s | 15.2 GB | good |
| Pixal3D (bf16) | 20,000 triangles | 330-390 s | 15.4 GB | good with the repairs below |

The peak is what ComfyUI takes when it is there, not what a model needs, so `models.rs` keeps its numbers.

**Pixal3D on AMD** needs two repairs of ComfyUI, one line each, which `assets/patch.rs` makes before ComfyUI starts (only with AMD's PyTorch, only if the
line is the known one; the original stays beside it as `*.py.original`). Both faults are in the software for AMD (PyTorch 2.9.1+rocm7.2.1), shown without
any model by comparing with the processor; look again with a newer one:
1. A batched `torch.linalg.solve` over about 25 MB fails: `UnwrapMesh` ended with `HIPBLAS_STATUS_ALLOC_FAILED`.
2. `F.linear` gives wrong numbers from row 4,194,304 on in fp16 (row 1,048,576 in float32), without an error. The last layer of the decoders has a row for
   each voxel, sorted by place (the robot: 4,739,583). So all behind a flat plane was missing (seed 516366431) or had noise for colors (seed 42).
With both, the same two seeds are right all round (327 and 360 s, peak 15.4 GB). The mesh check notices missing parts, but not bad colors.

## Built: the page in the settings (`crates/claude-hud/src/assets.rs`)

"Asset generation" under Global settings: one switch, off at first (`make_assets`). Off: not even the hardware is looked at. On: this PC, the best
model of each kind, licenses with a condition, why not a better one, and the size. The switch installs nothing.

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
- **Tried 2026-12-28** on the owner's desktop (RX 9070 XT, 16 GB; 64 GB; cable), only through the page: 101 GB in 28 minutes, 106 GB on the drive,
  `tar.exe` unpacks the real package, `--check-assets` 17 times `ok` in 15 s with ComfyUI on the card. Once "could not be put in its place: Access is
  denied": the rename in `unpack` is tried only once, and at that time a size count (`du`) of ours read in the folder (likely, not proven; Defender was on
  too). Since then `put` tries it again for a minute. "Continue the setup..." went on without loading the package again.
- The question always names mobile data, and warns if Windows calls the connection metered (`hardware.rs`, `metered`). Windows often does not know:
  the owner's metered Wi-Fi was "Unrestricted".

## What others do (looked up 2026-12-27)

- One engine with an MCP server and a skill: Claude calls "make a picture", never writes ComfyUI graphs itself; the workflows are fixed files with
  a few values to fill in (`Comfy-Org/comfy-skills`, `2233admin/comfyui-mcp`).
- 3D: words, then a concept picture, then the mesh, then a check of the mesh (shattered parts, spikes, flat sheets, too many triangles) with a
  retry, then a picture of it for Claude to look at (`Noamcelermajer/comfyui-text-to-3d-mcp`, MIT). Video too starts from a picture.
- Triangles by use there: a prop 800 / 3,000 / 8,000, a character 4,000 / 12,000.

## Decided by the owner (2026-12-28)

- **Projects:** off in each one, also after the setup; switched on under Project settings. Only then Claude gets the tools and a short text on how to use them.
- **Not by itself:** Claude suggests an asset that is missing and waits for a yes. What the owner asks for is made at once.
- No command to learn: the owner asks in the chat. The file goes into the project and shows in the panel at the right.

## Built: engine, workflows, tools (2026-12-28)

- `engine.rs` starts ComfyUI for a job (`127.0.0.1`, a free port, offline, no nodes of others, no window) and ends it after 3 minutes without
  work, with Claude, or at once if another project waits (`engine.lock`, `engine.wanted`). Its output: `engine.log` in the folder of the setup.
- `flows.rs`: one fixed workflow per family, values from the makers' templates. The test `every_workflow_fits_the_real_nodes` compares all 17 models
  with `tests/fixtures/comfy_nodes.json`, taken from the source of v0.50.0. For another version: `--check-assets` on a PC that has it.
- `studio.rs`: the tools `make_picture`, `make_video`, `make_3d_model`, `make_sound`, `make_music`, only those with a model; and `USE`, the text that
  makes Claude use them. A file only goes into the project, never over another one without `replace`. From words, a 3D model or a video of the
  14B model first gets a picture. Claude sees a small picture of each result; `mesh.rs` tells of loose pieces and flat models, `wave.rs`
  writes `.wav`, cuts silence and tells if a sound is silent.
- `server.rs` runs them beside the other tools, tells how far they are and lets Claude stop them. Claude gets `--assets <folder>` for its server
  (`App::given_tools`) only if the app's switch is on, the setup is done and "Let Claude make assets in this project" is on (`Choices::assets`,
  off at first, never for tasks through Secure Chat). A change starts Claude again once it is idle.
- ACE-Step with only the 0.6B text model has no composer (`generate_audio_codes: false`), and gets the file twice: ComfyUI's loader for one file
  takes it for another model (`comfy/sd.py`, `QWEN3_06B`). While it is made such a text model takes about 3 GB more.
- Tested with a stand-in for ComfyUI (`engine_fixture.rs`), once with a real Claude (Haiku). **Not tried:** ACE-Step
  XL Turbo with the 1.7B text model: the makers' template takes 4B.

## To try on a PC that may run models (branch `claude-hud-ag`)

For the owner's Claude there. It downloads tens of GB: not on a metered connection. Tell the owner before each step that takes long.

1. Needs Git, Rust (MSVC) and the C++ Build Tools of Visual Studio. `git clone -b claude-hud-ag https://github.com/ProhibitionWay/claude-hud`, then
   `cargo build --release`. In an existing clone: `git fetch origin`, `git switch claude-hud-ag`.
2. `target\release\claude-hud.exe --hardware` through a pipe or into a file: are the parts and the models right for this PC?
3. Start `target\release\claude-hud.exe --home C:\claude-hud-test <a test project>`: own settings, beside the app that runs. Under Settings, Updates
   turn off "Get new versions of the app by itself": a release has none of this yet.
4. **The owner** does this, not Claude: Settings, Asset generation: switch it on, read the licenses, "Set up...", agree.
5. `claude-hud.exe --check-assets`: every line has to say `ok`. A `WRONG` line names the node and the input: fix `flows.rs`.
6. One of each by hand, in the test project, from the small to the large: `claude-hud.exe --make-asset <folder of the setup> make_picture "{...}"`,
   with JSON such as `{"prompt": "a red apple, studio light", "file": "test/apple.png"}`; then `make_sound`, `make_music`, `make_3d_model` with
   `"picture": "test/apple.png"`, `make_video`. In PowerShell 5.1 write `\"` for each quote inside. Note time, the most graphics memory used, and
   how it looks. On an error: the last lines of `engine.log`.
7. Project settings, Asset generation: switch it on, and ask in the chat for a picture without naming a tool.
8. Write what was found into this file, "Not proven" above, and put measured needs into `models.rs`.

## Later

On strong PCs Direct3D-V3 (MIT) sharpens a finished mesh but takes its texture away, so a texture model has to follow: GameAsset-Tex-4B
(Apache 2.0, names only NVIDIA from 12 GB).
