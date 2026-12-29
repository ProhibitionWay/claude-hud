//! The workflows: one for each family of models, fixed, with a few values to fill in. Nodes and values are those of the makers' own
//! templates for ComfyUI v0.50.0 (`Comfy-Org/workflow_templates`); `check` compares them with a ComfyUI that runs.

use super::models::{Kind, Model};
use serde_json::{Map, Value, json};

/// What is asked for. Each kind uses only what it needs.
#[derive(Debug, Clone)]
pub struct Wish {
    pub prompt: String,
    /// In ComfyUI's folder `input`.
    pub picture: Option<String>,
    pub size: (u32, u32),
    pub seconds: f64,
    pub seed: u64,
    /// Without its background.
    pub cut_out: bool,
    pub triangles: u32,
    pub texture: u32,
    pub lyrics: String,
    pub bpm: u32,
    pub key: String,
    /// `flac` or `mp3`.
    pub sound: &'static str,
}

impl Default for Wish {
    fn default() -> Wish {
        Wish {
            prompt: String::new(),
            picture: None,
            size: (1024, 1024),
            seconds: 5.0,
            seed: 1,
            cut_out: false,
            triangles: 20_000,
            texture: 2048,
            lyrics: String::new(),
            bpm: 120,
            key: "C major".into(),
            sound: "flac",
        }
    }
}

/// What the makers of Qwen-Image and Wan advise against, in the language they trained it in.
const QWEN_NOT: &str = "低分辨率，低画质，肢体畸形，手指畸形，画面过饱和，蜡像感，人脸无细节，过度光滑，画面具有AI感。构图混乱。文字模糊，扭曲";
const WAN_NOT: &str = "色调艳丽，过曝，静态，细节模糊不清，字幕，风格，作品，画作，画面，静止，整体发灰，最差质量，低质量，JPEG压缩残留，丑陋的，残缺的，\
多余的手指，画得不好的手部，画得不好的脸部，畸形的，毁容的，形态畸形的肢体，手指融合，静止不动的画面，杂乱的背景，三条腿，背景人很多，倒着走";
const SD15_NOT: &str = "lowres, blurry, jpeg artifacts, watermark, text, signature, deformed, extra fingers";

/// The background remover comes with the 3D models. Pictures can use it too.
pub const CUTS: &str = "birefnet.safetensors";

impl Model {
    /// The file it has in this folder of ComfyUI.
    fn file(&self, folder: &str) -> &'static str {
        self.all(folder).first().copied().unwrap_or("missing.safetensors")
    }

    fn all(&self, folder: &str) -> Vec<&'static str> {
        let inside = |path: &&str| match path.rsplit_once('/') {
            Some((at, _)) => at.rsplit('/').next() == Some(folder),
            None => folder == "checkpoints",
        };
        let paths = self.files.iter().map(|f| f.path).filter(|p| inside(p));
        paths.map(|p| p.rsplit('/').next().unwrap_or(p)).collect()
    }

    fn has(&self, part: &str) -> bool {
        self.files.iter().any(|f| f.path.contains(part))
    }

    /// Pictures and videos: how many pixels it makes best, and by what its sides have to divide.
    pub fn canvas(&self) -> (u32, u32) {
        match self.kind {
            Kind::Image if self.has("qwen_image") => (1328 * 1328, 16),
            Kind::Image if self.has("z_image") => (1024 * 1024, 16),
            Kind::Image => (512 * 512, 64),
            _ if self.has("5B") => (1280 * 704, 32),
            // 720p needs the memory of the large cards.
            _ if self.has("14B_fp16") => (1280 * 720, 16),
            _ => (832 * 480, 16),
        }
    }

    /// Whether a video begins with a picture: `None` if it can't, `Some(true)` if it must.
    pub fn starts_with_picture(&self) -> Option<bool> {
        if self.has("t2v") { None } else { Some(self.has("_i2v")) }
    }

    /// The longest it makes in one piece, in seconds.
    pub fn longest(&self) -> f64 {
        match self.kind {
            Kind::Video => 5.0,
            Kind::Effects => 120.0,
            _ => 600.0,
        }
    }
}

/// `width:height` as near as this model can.
pub fn fit(model: &Model, ratio: f64) -> (u32, u32) {
    let (pixels, step) = model.canvas();
    let ratio = ratio.clamp(1.0 / 3.0, 3.0);
    let side = |length: f64| ((length / f64::from(step)).round() as u32).max(1) * step;
    let width = (f64::from(pixels) * ratio).sqrt();
    (side(width), side(width / ratio))
}

#[derive(Default)]
struct Flow(Map<String, Value>);

/// The output `slot` of the node `id`.
fn of(id: &str, slot: u8) -> Value {
    json!([id, slot])
}

impl Flow {
    fn add(&mut self, id: &str, class: &str, inputs: Value) -> &mut Flow {
        self.0.insert(id.into(), json!({"class_type": class, "inputs": inputs}));
        self
    }

    fn unet(&mut self, id: &str, file: &str) -> &mut Flow {
        self.add(id, "UNETLoader", json!({"unet_name": file, "weight_dtype": "default"}))
    }

    fn text_model(&mut self, file: &str, kind: &str) -> &mut Flow {
        self.add("text", "CLIPLoader", json!({"clip_name": file, "type": kind, "device": "default"}))
    }

    fn vae(&mut self, id: &str, file: &str) -> &mut Flow {
        self.add(id, "VAELoader", json!({"vae_name": file}))
    }

    fn words(&mut self, id: &str, text: &str) -> &mut Flow {
        self.add(id, "CLIPTextEncode", json!({"clip": of("text", 0), "text": text}))
    }

    /// `model`, `positive`, `negative`, `latent`; seed; steps, cfg, sampler, scheduler.
    fn sample(&mut self, id: &str, from: [Value; 4], seed: u64, how: (u32, f64, &str, &str)) -> &mut Flow {
        let [model, positive, negative, latent] = from;
        self.add(
            id,
            "KSampler",
            json!({"model": model, "positive": positive, "negative": negative, "latent_image": latent, "seed": seed,
                "steps": how.0, "cfg": how.1, "sampler_name": how.2, "scheduler": how.3, "denoise": 1.0}),
        )
    }

    fn sampled(&mut self, seed: u64, how: (u32, f64, &str, &str)) -> &mut Flow {
        self.sample("sample", [of("model", 0), of("yes", 0), of("no", 0), of("empty", 0)], seed, how)
    }

    fn picture(&mut self, wish: &Wish) {
        let mut images = of("decode", 0);
        if wish.cut_out {
            self.add("cutter", "LoadBackgroundRemovalModel", json!({"bg_removal_name": CUTS}));
            self.add("mask", "RemoveBackground", json!({"bg_removal_model": of("cutter", 0), "image": images}));
            // It wants to know what is to be clear, not what stays.
            self.add("clear", "InvertMask", json!({"mask": of("mask", 0)}));
            self.add("cut", "JoinImageWithAlpha", json!({"image": images, "alpha": of("clear", 0)}));
            images = of("cut", 0);
        }
        self.add("save", "SaveImage", json!({"images": images, "filename_prefix": "claude-hud/picture"}));
    }

    fn video(&mut self, fps: f64) {
        self.add("video", "CreateVideo", json!({"images": of("decode", 0), "fps": fps}));
        let how = json!({"video": of("video", 0), "filename_prefix": "claude-hud/video", "format": "mp4", "format.codec": "h264"});
        self.add("save", "SaveVideo", how);
    }

    fn sound(&mut self, wish: &Wish) {
        let mut how = json!({"audio": of("decode", 0), "filename_prefix": "claude-hud/sound", "format": wish.sound});
        if wish.sound == "mp3" {
            how["format.quality"] = "V0".into();
        }
        self.add("save", "SaveAudioAdvanced", how);
    }
}

/// The workflow of this model, as ComfyUI's `/prompt` takes it.
pub fn flow(model: &Model, wish: &Wish) -> Value {
    let mut f = Flow::default();
    match model.kind {
        Kind::Image => image(&mut f, model, wish),
        Kind::Video => video(&mut f, model, wish),
        Kind::Model3d => model3d(&mut f, model, wish),
        Kind::Effects => effects(&mut f, model, wish),
        Kind::Music => music(&mut f, model, wish),
    }
    Value::Object(f.0)
}

fn image(f: &mut Flow, m: &Model, wish: &Wish) {
    let size = json!({"width": wish.size.0, "height": wish.size.1, "batch_size": 1});
    if m.has("v1-5") {
        f.add("all", "CheckpointLoaderSimple", json!({"ckpt_name": m.file("checkpoints")}));
        for (id, text) in [("yes", wish.prompt.as_str()), ("no", SD15_NOT)] {
            f.add(id, "CLIPTextEncode", json!({"clip": of("all", 1), "text": text}));
        }
        f.add("empty", "EmptyLatentImage", size);
        let from = [of("all", 0), of("yes", 0), of("no", 0), of("empty", 0)];
        f.sample("sample", from, wish.seed, (25, 7.0, "dpmpp_2m", "karras"));
        f.add("decode", "VAEDecode", json!({"samples": of("sample", 0), "vae": of("all", 2)}));
        return f.picture(wish);
    }
    let qwen = m.has("qwen_image");
    f.unet("unet", m.file("diffusion_models"));
    f.text_model(m.file("text_encoders"), if qwen { "qwen_image" } else { "lumina2" });
    f.vae("vae", m.file("vae")).words("yes", &wish.prompt);
    f.add("empty", "EmptySD3LatentImage", size);
    let shift = if qwen { 3.1 } else { 3.0 };
    f.add("model", "ModelSamplingAuraFlow", json!({"model": of("unet", 0), "shift": shift}));
    if qwen {
        f.words("no", QWEN_NOT).sampled(wish.seed, (50, 4.0, "euler", "simple"));
    } else {
        f.add("no", "ConditioningZeroOut", json!({"conditioning": of("yes", 0)}));
        f.sampled(wish.seed, (8, 1.0, "res_multistep", "simple"));
    }
    f.add("decode", "VAEDecode", json!({"samples": of("sample", 0), "vae": of("vae", 0)}));
    f.picture(wish);
}

/// Wan makes 4 frames at a time, and one before them.
fn frames(seconds: f64, fps: f64) -> u32 {
    (seconds * fps / 4.0).round().max(1.0) as u32 * 4 + 1
}

fn video(f: &mut Flow, m: &Model, wish: &Wish) {
    let (w, h) = wish.size;
    f.text_model(m.file("text_encoders"), "wan").vae("vae", m.file("vae"));
    f.words("yes", &wish.prompt).words("no", WAN_NOT);
    if let Some(picture) = &wish.picture {
        f.add("picture", "LoadImage", json!({"image": picture}));
    }
    let decode = json!({"samples": of("sample", 0), "vae": of("vae", 0)});
    if m.has("_i2v") {
        // One model for the rough shape, one for the details, each with its LoRA that needs 4 steps in place of 20.
        for (id, n) in [("high", 0), ("low", 1)] {
            let of_kind = |folder: &str| m.all(folder).get(n).copied().unwrap_or("missing.safetensors");
            let (unet, fast) = (format!("{id} unet"), format!("{id} fast"));
            f.unet(&unet, of_kind("diffusion_models"));
            let lora = json!({"model": of(&unet, 0), "lora_name": of_kind("loras"), "strength_model": 1.0});
            f.add(&fast, "LoraLoaderModelOnly", lora);
            f.add(id, "ModelSamplingSD3", json!({"model": of(&fast, 0), "shift": 5.0}));
        }
        let start = json!({"positive": of("yes", 0), "negative": of("no", 0), "vae": of("vae", 0), "width": w, "height": h,
            "length": frames(wish.seconds, 16.0), "batch_size": 1, "start_image": of("picture", 0)});
        f.add("start", "WanImageToVideo", start);
        let mut half = |id: &str, model: &str, latent: Value, first: bool| {
            let on = |yes: bool| if yes { "enable" } else { "disable" };
            let (from, to) = if first { (0, 2) } else { (2, 4) };
            f.add(
                id,
                "KSamplerAdvanced",
                json!({"model": of(model, 0), "positive": of("start", 0), "negative": of("start", 1), "latent_image": latent,
                    "add_noise": on(first), "noise_seed": if first { wish.seed } else { 0 }, "steps": 4, "cfg": 1.0,
                    "sampler_name": "euler", "scheduler": "simple", "start_at_step": from, "end_at_step": to,
                    "return_with_leftover_noise": on(first)}),
            );
        };
        half("rough", "high", of("start", 2), true);
        half("sample", "low", of("rough", 0), false);
        f.add("decode", "VAEDecode", decode);
        return f.video(16.0);
    }
    f.unet("unet", m.file("diffusion_models"));
    f.add("model", "ModelSamplingSD3", json!({"model": of("unet", 0), "shift": 8.0}));
    let fps = if m.has("ti2v") { 24.0 } else { 16.0 };
    let mut empty = json!({"width": w, "height": h, "length": frames(wish.seconds, fps), "batch_size": 1});
    if m.has("ti2v") {
        empty["vae"] = of("vae", 0);
        if wish.picture.is_some() {
            empty["start_image"] = of("picture", 0);
        }
        f.add("empty", "Wan22ImageToVideoLatent", empty).sampled(wish.seed, (20, 5.0, "uni_pc", "simple"));
    } else {
        f.add("empty", "EmptyHunyuanLatentVideo", empty).sampled(wish.seed, (30, 6.0, "uni_pc", "simple"));
    }
    f.add("decode", "VAEDecode", decode);
    f.video(fps);
}

/// Pixal3D: the picture without its background, its depth, the rough shape, the fine shape, the colors; then a mesh of the wanted size
/// that gets back in its textures what it lost in triangles.
fn model3d(f: &mut Flow, m: &Model, wish: &Wish) {
    let large = !m.has("int8");
    f.add("picture", "LoadImage", json!({"image": wish.picture.as_deref().unwrap_or("missing.png")}));
    f.add("cutter", "LoadBackgroundRemovalModel", json!({"bg_removal_name": m.file("background_removal")}));
    f.add("mask", "RemoveBackground", json!({"bg_removal_model": of("cutter", 0), "image": of("picture", 0)}));
    let crop = json!({"images": of("picture", 0), "masks": of("mask", 0), "width": 1024, "height": 1024, "pad_factor": 1.1,
        "grow_mask": 0, "background": "#000000"});
    f.add("subject", "ImageCropToMask", crop);
    f.add("depth model", "LoadMoGeModel", json!({"model_name": m.file("geometry_estimation")}));
    let depth = json!({"moge_model": of("depth model", 0), "image": of("subject", 0), "resolution_level": 9, "fov_x_degrees": 0.0,
        "batch_size": 4, "force_projection": true, "apply_mask": true, "refine_steps": 3});
    f.add("depth", "MoGeInference", depth);
    let angle = json!({"moge_geometry": of("depth", 0), "axis": "horizontal", "unit": "degrees"});
    f.add("angle", "MoGeGeometryToFOV", angle);
    f.add("sees", "CLIPVisionLoader", json!({"clip_name": m.file("clip_vision")}));
    let seen = json!({"clip_vision_model": of("sees", 0), "image": of("subject", 0), "camera_angle_x": of("angle", 0)});
    f.add("seen", "Pixal3DConditioning", seen);
    let vaes = m.all("vae");
    let vae = |part: &str| vaes.iter().find(|f| f.contains(part)).copied().unwrap_or("missing.safetensors");
    f.vae("shape vae", vae("shape")).vae("color vae", vae("texture")).unet("unet", m.file("diffusion_models"));

    // Without guidance at the start, and toned down after it.
    let guided = |f: &mut Flow, id: &str, from: f64, scale: f64| {
        let limits = format!("{id} limits");
        let range = json!({"model": of("unet", 0), "cfg": 1.0, "start_percent": from, "end_percent": 1.0});
        f.add(&limits, "CFGOverride", range);
        f.add(id, "RescaleCFG", json!({"model": of(&limits, 0), "multiplier": scale}));
    };
    guided(f, "rough guided", 0.667, 0.7);
    guided(f, "fine", 0.769, 0.5);
    f.add("rough", "ModelSamplingSD3", json!({"model": of("rough guided", 0), "shift": 5.0}));
    f.add("empty", "EmptyTrellis2LatentStructure", json!({"batch_size": 1}));
    let from = [of("rough", 0), of("seen", 0), of("seen", 1), of("empty", 0)];
    f.sample("rough shape", from, wish.seed, (12, 7.5, "euler", "normal"));
    let voxels = json!({"samples": of("rough shape", 0), "vae": of("shape vae", 0), "resolution": "32"});
    f.add("voxels", "VaeDecodeStructureTrellis2", voxels);
    let stage = json!({"positive": of("seen", 0), "negative": of("seen", 1), "voxel": of("voxels", 0)});
    f.add("shape", "Trellis2ShapeStage", stage);
    let next = |stage: &str, model: &str| [of(model, 0), of(stage, 0), of(stage, 1), of(stage, 2)];
    f.sample("shape done", next("shape", "fine"), wish.seed, (20, 7.5, "euler", "normal"));
    let up = json!({"positive": of("shape", 0), "negative": of("shape", 1), "shape_latent": of("shape done", 0), "vae": of("shape vae", 0),
        "target_resolution": if large { 1536 } else { 1024 }});
    f.add("detail", "Trellis2UpsampleStage", up);
    f.sample("detail done", next("detail", "fine"), wish.seed, (12, 7.5, "euler", "simple"));
    f.add("raw", "VaeDecodeShapeTrellis", json!({"samples": of("detail done", 0), "vae": of("shape vae", 0)}));
    let stage = json!({"positive": of("detail", 0), "negative": of("detail", 1), "shape_latent": of("detail done", 0)});
    f.add("color", "Trellis2TextureStage", stage);
    f.sample("color done", next("color", "unet"), wish.seed, (12, 1.0, "euler", "normal"));
    let colors = json!({"samples": of("color done", 0), "vae": of("color vae", 0), "shape_subdivides": of("raw", 1)});
    f.add("colors", "VaeDecodeTextureTrellis", colors);

    let solid = json!({"mesh": of("raw", 0), "resolution": 768, "sign_mode": "solid", "sign_mode.fill": 20.0, "sign_mode.qef": false,
        "band": 1.0, "project_back": 0.0, "fix_poles": false, "smooth_iters": 20, "drop_small_components": 0.01,
        "precluster_max_verts": 20_000_000});
    f.add("solid", "RemeshMesh", solid);
    let fewer = json!({"mesh": of("solid", 0), "target_face_count": wish.triangles, "placement_mode": "midpoint"});
    f.add("fewer", "DecimateMesh", fewer);
    f.add("smooth", "MeshSmoothNormals", json!({"mesh": of("fewer", 0), "crease_angle": 180.0}));
    let unwrap = json!({"mesh": of("smooth", 0), "segmenter": "pec", "resolution": wish.texture, "padding": 1, "weld_distance": 0.0002});
    f.add("low", "UnwrapMesh", unwrap);
    let bake = json!({"mesh": of("low", 0), "voxel_colors": of("colors", 0), "texture_size": wish.texture, "reference_mesh": of("raw", 0)});
    f.add("baked", "BakeTextureFromVoxel", bake);
    let bumps = json!({"low_poly": of("low", 0), "high_poly": of("solid", 0), "resolution": wish.texture, "cage_distance": 0.05,
        "ignore_backfaces": true});
    f.add("bumps", "BakeNormalMapFromMesh", bumps);
    let shade = json!({"low_poly": of("low", 0), "high_poly": of("solid", 0), "resolution": 1024, "samples": 64, "max_distance": 0.71,
        "strength": 1.0, "bias": 0.01});
    f.add("shade", "BakeAmbientOcclusion", shade);
    let whole = json!({"mesh": of("low", 0), "base_color": of("baked", 0), "metallic": of("baked", 1), "roughness": of("baked", 2),
        "occlusion": of("shade", 0), "normal_map": of("bumps", 0)});
    f.add("whole", "ApplyTextureToMesh", whole);
    f.add("done", "MeshSmoothNormals", json!({"mesh": of("whole", 0), "crease_angle": 180.0}));
    f.add("save", "SaveGLB", json!({"mesh": of("done", 0), "filename_prefix": "claude-hud/model"}));
}

fn effects(f: &mut Flow, m: &Model, wish: &Wish) {
    f.add("all", "CheckpointLoaderSimple", json!({"ckpt_name": m.file("checkpoints")}));
    f.text_model(m.file("text_encoders"), "stable_audio").words("yes", &wish.prompt).words("no", "");
    f.add("empty", "EmptyLatentAudio", json!({"seconds": wish.seconds, "batch_size": 1}));
    let from = [of("all", 0), of("yes", 0), of("no", 0), of("empty", 0)];
    f.sample("sample", from, wish.seed, (8, 1.0, "lcm", "simple"));
    f.add("decode", "VAEDecodeAudio", json!({"samples": of("sample", 0), "vae": of("all", 2)}));
    f.sound(wish);
}

fn music(f: &mut Flow, m: &Model, wish: &Wish) {
    // With only the small text model there is no composer. ComfyUI has no loader for that one alone, so it gets the file twice.
    let texts = m.all("text_encoders");
    let (small, composer) = (texts[0], texts.get(1));
    let both =
        json!({"clip_name1": small, "clip_name2": composer.unwrap_or(&small), "type": "ace", "device": "default"});
    f.add("text", "DualCLIPLoader", both);
    f.unet("unet", m.file("diffusion_models")).vae("vae", m.file("vae"));
    f.add("model", "ModelSamplingAuraFlow", json!({"model": of("unet", 0), "shift": 3.0}));
    let lyrics = if wish.lyrics.trim().is_empty() { "[Instrumental]" } else { &wish.lyrics };
    let words = json!({"clip": of("text", 0), "tags": wish.prompt, "lyrics": lyrics, "seed": wish.seed, "bpm": wish.bpm,
        "duration": wish.seconds, "timesignature": "4", "language": "en", "keyscale": wish.key, "generate_audio_codes": composer.is_some(),
        "cfg_scale": 2.0, "temperature": 0.85, "top_p": 0.9, "top_k": 0, "min_p": 0.0});
    f.add("yes", "TextEncodeAceStepAudio1.5", words);
    f.add("no", "ConditioningZeroOut", json!({"conditioning": of("yes", 0)}));
    f.add("empty", "EmptyAceStep1.5LatentAudio", json!({"seconds": wish.seconds, "batch_size": 1}));
    let how = if m.has("sft") { (50, 7.0, "euler", "simple") } else { (8, 1.0, "euler", "simple") };
    f.sampled(wish.seed, how);
    f.add("decode", "VAEDecodeAudio", json!({"samples": of("sample", 0), "vae": of("vae", 0)}));
    f.sound(wish);
}

/// What in the workflow does not fit to the nodes of a ComfyUI (`/object_info`). `files`: also whether the models are there.
pub fn check(flow: &Value, nodes: &Value, files: bool) -> Vec<String> {
    let mut wrong = Vec::new();
    for (id, node) in flow.as_object().into_iter().flatten() {
        let class = node["class_type"].as_str().unwrap_or_default();
        let known = &nodes[class];
        if !known.is_object() {
            wrong.push(format!("{class}: ComfyUI has no such node"));
            continue;
        }
        let mut inputs: Map<String, Value> = Map::new();
        let mut needed = Vec::new();
        take(&known["input"], "", &node["inputs"], &mut inputs, &mut needed);
        for name in needed.iter().filter(|n| node["inputs"].get(n.as_str()).is_none()) {
            wrong.push(format!("{class} \"{id}\": {name} is missing"));
        }
        for (name, value) in node["inputs"].as_object().into_iter().flatten() {
            let Some(want) = inputs.get(name) else {
                wrong.push(format!("{class} \"{id}\": it has no {name}"));
                continue;
            };
            if let Some(why) = misfit(value, want, flow, nodes, files) {
                wrong.push(format!("{class} \"{id}\": {name} {why}"));
            }
        }
    }
    wrong
}

/// All inputs of a node by name, also those that belong to a choice: `format.codec` is there once `format` is chosen.
fn take(spec: &Value, before: &str, given: &Value, all: &mut Map<String, Value>, needed: &mut Vec<String>) {
    for part in ["required", "optional"] {
        for (name, want) in spec[part].as_object().into_iter().flatten() {
            let name = format!("{before}{name}");
            if part == "required" {
                needed.push(name.clone());
            }
            let options = want[1]["options"].as_array().into_iter().flatten();
            for option in options.filter(|o| o["key"].is_string() && o["key"] == given[&name]) {
                take(&option["inputs"], &format!("{name}."), given, all, needed);
            }
            all.insert(name, want.clone());
        }
    }
}

fn misfit(value: &Value, want: &Value, flow: &Value, nodes: &Value, files: bool) -> Option<String> {
    let kind = want[0].as_str();
    if let Some([from, slot]) = value.as_array().map(Vec::as_slice) {
        let class = flow[from.as_str()?]["class_type"].as_str().unwrap_or_default();
        let gives = nodes[class]["output"].as_array().and_then(|o| o.get(slot.as_u64()? as usize));
        let Some(gives) = gives else { return Some(format!("wants output {slot} of {class}, which is not there")) };
        let (gives, takes) = (gives.as_str().unwrap_or("*"), kind.unwrap_or("COMBO"));
        let fits = takes.split(',').any(|t| t == "*" || gives == "*" || gives.split(',').any(|g| g == t));
        return (!fits).then(|| format!("takes {takes} and gets {gives} from {class}"));
    }
    let options = want[0].as_array().or(want[1]["options"].as_array());
    if let Some(options) = options {
        let is = |o: &Value| o == value || o["key"] == *value;
        let file = value.as_str().is_some_and(|v| v.ends_with(".safetensors"));
        let bad = !options.iter().any(is) && (files || !file);
        return bad.then(|| format!("can't be {value}"));
    }
    let right = match kind {
        Some("INT") => value.is_u64() || value.is_i64(),
        Some("FLOAT") => value.is_number(),
        Some("STRING" | "COLOR") => value.is_string(),
        Some("BOOLEAN") => value.is_boolean(),
        _ => true,
    };
    if !right {
        return Some(format!("can't be {value}"));
    }
    let limit = |key: &str| want[1][key].as_f64();
    let n = value.as_f64()?;
    let outside = limit("min").is_some_and(|min| n < min) || limit("max").is_some_and(|max| n > max);
    outside.then(|| format!("can't be {value}: it is outside of its limits"))
}
