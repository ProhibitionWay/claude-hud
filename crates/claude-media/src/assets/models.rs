//! The models, by hand: what each needs, where its files are, and who may use it. All are packages of ComfyUI's makers for their own
//! program (`huggingface.co/Comfy-Org`). Sizes and SHA-256 are those of Hugging Face, looked up on 2026-12-27; the test
//! `live_the_files_are_as_in_the_table` compares them again.

use super::cards::Maker;

/// What is made. Sounds have two kinds of model: one for effects, one for music.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Image,
    Video,
    Model3d,
    Effects,
    Music,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Image, Kind::Video, Kind::Model3d, Kind::Effects, Kind::Music];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Image => "Images",
            Kind::Video => "Videos",
            Kind::Model3d => "3D models",
            Kind::Effects => "Sound effects",
            Kind::Music => "Music",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct File {
    /// Below `huggingface.co/Comfy-Org`.
    pub repo: &'static str,
    pub path: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

/// Where the need for graphics memory comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    /// The makers of the model or of the engine say so there.
    Stated(&'static str),
    /// Ours: from the size of the files, or from what others tell. Not tried yet.
    Estimate(&'static str),
}

/// Who may use what it makes, and for what.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Terms {
    /// Apache 2.0 or MIT: also for money.
    Free(&'static str),
    /// Also for money, with a condition the owner has to know.
    Condition(&'static str),
}

#[derive(Debug, PartialEq)]
pub struct Model {
    pub kind: Kind,
    pub name: &'static str,
    /// What comes out.
    pub makes: &'static str,
    /// GB as cards and memory are sold.
    pub vram: u32,
    pub ram: u32,
    /// The slowest card (`Card::speed`) with which one does not wait for hours.
    pub speed: u8,
    /// It can also run without a graphics card, on a good processor.
    pub cpu: bool,
    /// Said by nobody who should know that it runs on cards of AMD or Intel: people did it on their own.
    pub only_nvidia_proven: bool,
    pub basis: Basis,
    pub terms: Terms,
    pub files: &'static [&'static File],
}

/// ComfyUI as one folder with its own Python, for one maker of cards.
#[derive(Debug, PartialEq, Eq)]
pub struct Package {
    pub version: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
}

pub const ENGINE_VERSION: &str = "v0.50.0";

macro_rules! package {
    ($name:ident $file:literal $bytes:literal $sha:literal) => {
        static $name: Package = Package {
            version: ENGINE_VERSION,
            url: concat!("https://github.com/Comfy-Org/ComfyUI/releases/download/v0.50.0/", $file),
            bytes: $bytes,
            sha256: $sha,
        };
    };
}

package!(NVIDIA "ComfyUI_windows_portable_nvidia.7z" 1970315900 "ee186ed7678eba4ce4afde6c1d4c0ff8eff708043fa7bf926c2bdb28e7b59f1d");
package!(AMD "ComfyUI_windows_portable_amd.7z" 1587621825 "e225d57f159956f0625d7118ce92f6a370e01d71751b7440c55cb3ed8baf7563");
package!(INTEL "ComfyUI_windows_portable_intel.7z" 1403003776 "85404bb9242ed73f56c0eef7eb67f766433632744ecd93bfbb4789f6a146bbc7");

/// Without a card any of them runs on the processor, so the smallest.
pub fn engine(maker: Option<Maker>) -> &'static Package {
    match maker {
        Some(Maker::Nvidia) => &NVIDIA,
        Some(Maker::Amd) => &AMD,
        Some(Maker::Intel) | None => &INTEL,
    }
}

macro_rules! files {
    ($($name:ident = $repo:literal $path:literal $bytes:literal $sha:literal;)*) => {
        $(static $name: File = File { repo: $repo, path: $path, bytes: $bytes, sha256: $sha };)*
    };
}

files! {
QWEN_BF16 = "Qwen-Image" "split_files/diffusion_models/qwen_image_2512_bf16.safetensors" 40861031488 "cbf55390fff27dbc785046d7007b04e0c5dd7421e7ef128f2831eacb53a8e075";
QWEN_FP8 = "Qwen-Image" "split_files/diffusion_models/qwen_image_2512_fp8_e4m3fn.safetensors" 20430679144 "5dc80554d5d83390046a2f4a94ece06afb7700bf7b0aaf8bde9769793875876b";
QWEN_TEXT = "Qwen-Image" "split_files/text_encoders/qwen_2.5_vl_7b.safetensors" 16584415576 "cfafd739459bc86257397259f612a9aee88e5b98e85b5c0d0d1717e898b3463a";
QWEN_TEXT_FP8 = "Qwen-Image" "split_files/text_encoders/qwen_2.5_vl_7b_fp8_scaled.safetensors" 9384670680 "cb5636d852a0ea6a9075ab1bef496c0db7aef13c02350571e388aea959c5c0b4";
QWEN_VAE = "Qwen-Image" "split_files/vae/qwen_image_vae.safetensors" 253806246 "a70580f0213e67967ee9c95f05bb400e8fb08307e017a924bf3441223e023d1f";
Z_BF16 = "Z-Image-Turbo" "split_files/diffusion_models/z_image_turbo_bf16.safetensors" 12309866400 "2407613050b809ffdff18a4ac99af83ea6b95443ecebdf80e064a79c825574a6";
Z_INT8 = "Z-Image-Turbo" "split_files/diffusion_models/z_image_turbo_int8_convrot.safetensors" 6201001296 "be517ebd47c912a5626a588e1aeea43e6be4a43c0cdcd2b48a2a780d9f358635";
Z_TEXT = "Z-Image-Turbo" "split_files/text_encoders/qwen_3_4b.safetensors" 8044982048 "6c671498573ac2f7a5501502ccce8d2b08ea6ca2f661c458e708f36b36edfc5a";
Z_TEXT_FP4 = "Z-Image-Turbo" "split_files/text_encoders/qwen_3_4b_fp4_mixed.safetensors" 3479416193 "7ca32dcf07dfe7692945d80fff86e3a74cb83c6206b9b223ac6836b939bb85d6";
Z_VAE = "Z-Image-Turbo" "split_files/vae/ae.safetensors" 335304388 "afc8e28272cd15db3919bacdb6918ce9c1ed22e96cb12c4d5ed0fba823529e38";
SD15 = "stable-diffusion-1.5" "v1-5-pruned-emaonly-fp16.safetensors" 2132696762 "e9476a13728cd75d8279f6ec8bad753a66a1957ca375a1464dc63b37db6e3916";
WAN14_HIGH = "Wan-2.2" "split_files/diffusion_models/wan2.2_i2v_high_noise_14B_fp16.safetensors" 28577914792 "c21c21efa368d529a982a7d89dd11d86608b5937cae9a125d0ffe5491918a100";
WAN14_LOW = "Wan-2.2" "split_files/diffusion_models/wan2.2_i2v_low_noise_14B_fp16.safetensors" 28577914792 "edb89340c8a6fbf1a70e76a839ae01eaf7d289f05ea1ebd6b1a3fc6f533826e9";
WAN14_HIGH_FP8 = "Wan-2.2" "split_files/diffusion_models/wan2.2_i2v_high_noise_14B_fp8_scaled.safetensors" 14294742832 "6122e79d55e0f235698d11d657f3b196c5273c830da00b2b013c5a048d5e6a42";
WAN14_LOW_FP8 = "Wan-2.2" "split_files/diffusion_models/wan2.2_i2v_low_noise_14B_fp8_scaled.safetensors" 14294742832 "5471a457b6ac404202a5fbe6c11595a3d5641fc766b00f38763f72303fffc21e";
WAN14_FAST_HIGH = "Wan-2.2" "split_files/loras/wan2.2_i2v_lightx2v_4steps_lora_v1_high_noise.safetensors" 1226977424 "d176c808d6fc461999b68e321efcb7501b20b8c3797523ed0df14f7d1deff11e";
WAN14_FAST_LOW = "Wan-2.2" "split_files/loras/wan2.2_i2v_lightx2v_4steps_lora_v1_low_noise.safetensors" 1226977424 "024f21de095bc8fad9809ded3e9e49a2e170dcf27075da8145ba7d60d8aab7f9";
WAN5 = "Wan-2.2" "split_files/diffusion_models/wan2.2_ti2v_5B_fp16.safetensors" 9999658848 "456f901338bd9eadbded3828b819109a9b68e8a525ca5cf8d0049a69fcfeca1e";
WAN5_VAE = "Wan-2.2" "split_files/vae/wan2.2_vae.safetensors" 1409400960 "e40321bd36b9709991dae2530eb4ac303dd168276980d3e9bc4b6e2b75fed156";
WAN1 = "Wan-2.1" "split_files/diffusion_models/wan2.1_t2v_1.3B_fp16.safetensors" 2838303560 "be531024cd9018cb5b48c40cfbb6a6191645b1c792eb8bf4f8c1c6e10f924dc5";
WAN_TEXT = "Wan-2.2" "split_files/text_encoders/umt5_xxl_fp16.safetensors" 11366399385 "7b8850f1961e1cf8a77cca4c964a358d303f490833c6c087d0cff4b2f99db2af";
WAN_TEXT_FP8 = "Wan-2.2" "split_files/text_encoders/umt5_xxl_fp8_e4m3fn_scaled.safetensors" 6735906897 "c3355d30191f1f066b26d93fba017ae9809dce6c627dda5f6a66eaa651204f68";
WAN_TEXT_INT8 = "Wan-2.2" "split_files/text_encoders/umt5_xxl_int8_convrot.safetensors" 5690749617 "79e9ab4946df522669350682a59efd9d9cf4f5db84b2e6f7e4e56d3647247c57";
WAN_VAE = "Wan-2.2" "split_files/vae/wan_2.1_vae.safetensors" 253815318 "2fc39d31359a4b0a64f55876d8ff7fa8d780956ae2cb13463b0223e15148976b";
PIXAL = "Pixal3D" "diffusion_models/pixal3d_bf16.safetensors" 10999317704 "5f3cd67b7ff9104d810754bcd89e47a6c2393e41f8c0a808d0dead37802d85fe";
PIXAL_INT8 = "Pixal3D" "diffusion_models/pixal3d_int8_convrot.safetensors" 5584555824 "4621eac3b715484f79303c7152af641fe0b2b14f4d0e3d394fd6922d00f955ec";
PIXAL_SEES = "Pixal3D" "clip_vision/dino_v3_L_naf_fp32.safetensors" 1215214176 "4ad2ec4e0879a5b5b04cd97325cc37da954a7b6edca5170b86510f17f2b2290f";
PIXAL_DEPTH = "MoGe" "geometry_estimation/moge_2_vitl_normal_fp16.safetensors" 661859924 "cb1a692d03235671e959e81360d7b4d9f44aefadb1f852d6ca6aa17799d5e31f";
PIXAL_CUTS = "BiRefNet" "background_removal/birefnet.safetensors" 444473596 "9ab37426bf4de0567af6b5d21b16151357149139362e6e8992021b8ce356a154";
PIXAL_SHAPE = "Pixal3D" "vae/trellis_2_shape_vae_bf16.safetensors" 1095844024 "de0cb4949a76c59ee5c091a995a69bcc8c51d5aeda939f0c641a50d2a72341f4";
PIXAL_COLOR = "Pixal3D" "vae/trellis_2_texture_vae_bf16.safetensors" 948461364 "714e5ebf094a610e12a8e3b5175c18a62f37f6ea4218acb6073644456b73ab0e";
STABLE_MEDIUM = "stable-audio-3" "checkpoints/stable_audio_3_medium.safetensors" 9222116660 "48d9c65e290e7bcd5194e0633bfc2424a59ee9683f5c2d58762d997b7d8ce0b5";
STABLE_SMALL = "stable-audio-3" "checkpoints/stable_audio_3_small_sfx.safetensors" 2270384940 "ed9cf1b6172f1a8c2921a9560c21109ff3239524563ced9dce6dcdef41e2f515";
STABLE_TEXT = "stable-audio-3" "text_encoders/t5gemma_b_b_ul2.safetensors" 1187264003 "1e1eba25be8872edb0d3c6335c6658fd6388e7b14b60da6e454e404cfcd8150e";
ACE = "ACE-Step-1.5" "split_files/diffusion_models/acestep_v1.5_turbo.safetensors" 4787825604 "3f6e0797fad420a39bd33979eb6e840e30989e34a3794e843d23b60ec6e422d7";
ACE_XL_SFT = "ACE-Step-1.5" "split_files/diffusion_models/acestep_v1.5_xl_sft_bf16.safetensors" 9974719930 "3c05ae268353b3540fb1fd7db4fd77ffbda9802ec641b624e15648e030ecf3ce";
ACE_XL_TURBO = "ACE-Step-1.5" "split_files/diffusion_models/acestep_v1.5_xl_turbo_bf16.safetensors" 9974719892 "86a1afb0a1f711f0e3304ff65d874df3ae6783db683dcf982513fb9b6d14ae71";
ACE_TEXT_06 = "ACE-Step-1.5" "split_files/text_encoders/qwen_0.6b_ace15.safetensors" 1191588248 "fd4590c82153b8ddb67e15a2e7aaa8afa8b83a858c8a9b82a4831063156aa7a7";
ACE_TEXT_17 = "ACE-Step-1.5" "split_files/text_encoders/qwen_1.7b_ace15.safetensors" 3708523360 "ed63e9247d1f55f3ace04fa11e95b085fc82d459c82c5626f0b2e37b91ebd710";
ACE_TEXT_4 = "ACE-Step-1.5" "split_files/text_encoders/qwen_4b_ace15.safetensors" 8379154232 "ffe5ffb855086c2ab55e467e9859fb01894781020a0376484dd19de166b79873";
ACE_VAE = "ACE-Step-1.5" "split_files/vae/ace_1.5_vae.safetensors" 337431732 "6de92e3a862acd287e08b024ac90f0783a8635451b728721a33ff03565bcb2bb";
}

const APACHE: Terms = Terms::Free("Apache 2.0");
const MIT: Terms = Terms::Free("MIT");
const STABILITY: Terms = Terms::Condition("Stability AI Community, free while you earn less than $1M a year");
const PIXAL_TERMS: Terms = Terms::Condition(
    "MIT, but its helper DINOv3 has a license of its own from Meta: ai.meta.com/resources/models-and-libraries/dinov3-license",
);
const ACE_TABLE: Basis = Basis::Stated("https://github.com/ace-step/ACE-Step-1.5");
const FROM_FILES: Basis = Basis::Estimate("from the size of its files");

/// The best of each kind first. The first one that fits is taken.
pub static MODELS: &[Model] = &[
    Model {
        kind: Kind::Image,
        name: "Qwen-Image 2512",
        makes: "about 1.7 megapixels, the best with text in the picture",
        vram: 48,
        ram: 64,
        speed: 4,
        cpu: false,
        only_nvidia_proven: false,
        basis: FROM_FILES,
        terms: APACHE,
        files: &[&QWEN_BF16, &QWEN_TEXT, &QWEN_VAE],
    },
    Model {
        kind: Kind::Image,
        name: "Qwen-Image 2512 (fp8)",
        makes: "about 1.7 megapixels, the best with text in the picture",
        vram: 24,
        ram: 32,
        speed: 3,
        cpu: false,
        only_nvidia_proven: false,
        basis: FROM_FILES,
        terms: APACHE,
        files: &[&QWEN_FP8, &QWEN_TEXT_FP8, &QWEN_VAE],
    },
    Model {
        kind: Kind::Image,
        name: "Z-Image Turbo",
        makes: "1024 x 1024, in 8 steps",
        vram: 16,
        ram: 32,
        speed: 1,
        cpu: false,
        only_nvidia_proven: false,
        basis: Basis::Stated("https://huggingface.co/Tongyi-MAI/Z-Image-Turbo"),
        terms: APACHE,
        files: &[&Z_BF16, &Z_TEXT, &Z_VAE],
    },
    Model {
        kind: Kind::Image,
        name: "Z-Image Turbo (int8)",
        makes: "1024 x 1024, in 8 steps",
        vram: 8,
        ram: 16,
        speed: 1,
        cpu: false,
        only_nvidia_proven: false,
        basis: FROM_FILES,
        terms: APACHE,
        files: &[&Z_INT8, &Z_TEXT_FP4, &Z_VAE],
    },
    Model {
        kind: Kind::Image,
        name: "Stable Diffusion 1.5",
        makes: "512 x 512, clearly weaker than the others",
        vram: 4,
        ram: 8,
        speed: 1,
        cpu: false,
        only_nvidia_proven: false,
        basis: FROM_FILES,
        terms: Terms::Condition("CreativeML OpenRAIL-M: free, but not for the harmful uses it lists"),
        files: &[&SD15],
    },
    Model {
        kind: Kind::Video,
        name: "Wan 2.2 14B",
        makes: "a picture set in motion, 5 seconds, up to 720p",
        vram: 32,
        ram: 64,
        speed: 4,
        cpu: false,
        only_nvidia_proven: false,
        basis: FROM_FILES,
        terms: APACHE,
        files: &[&WAN14_HIGH, &WAN14_LOW, &WAN14_FAST_HIGH, &WAN14_FAST_LOW, &WAN_TEXT, &WAN_VAE],
    },
    Model {
        kind: Kind::Video,
        name: "Wan 2.2 14B (fp8)",
        makes: "a picture set in motion, 5 seconds, up to 720p",
        vram: 16,
        ram: 32,
        speed: 2,
        cpu: false,
        only_nvidia_proven: false,
        basis: FROM_FILES,
        terms: APACHE,
        files: &[&WAN14_HIGH_FP8, &WAN14_LOW_FP8, &WAN14_FAST_HIGH, &WAN14_FAST_LOW, &WAN_TEXT_FP8, &WAN_VAE],
    },
    Model {
        kind: Kind::Video,
        name: "Wan 2.2 5B",
        makes: "from words or a picture, 5 seconds, 720p at 24 fps",
        vram: 8,
        ram: 32,
        speed: 2,
        cpu: false,
        only_nvidia_proven: false,
        basis: Basis::Stated("https://docs.comfy.org/tutorials/video/wan/wan2_2"),
        terms: APACHE,
        files: &[&WAN5, &WAN_TEXT_FP8, &WAN5_VAE],
    },
    Model {
        kind: Kind::Video,
        name: "Wan 2.1 1.3B",
        makes: "from words only, 5 seconds, 480p",
        vram: 6,
        ram: 16,
        speed: 1,
        cpu: false,
        only_nvidia_proven: false,
        basis: FROM_FILES,
        terms: APACHE,
        files: &[&WAN1, &WAN_TEXT_INT8, &WAN_VAE],
    },
    Model {
        kind: Kind::Model3d,
        name: "Pixal3D",
        makes: "a mesh with PBR textures from one picture",
        vram: 16,
        ram: 32,
        speed: 2,
        cpu: false,
        only_nvidia_proven: true,
        basis: Basis::Estimate("from the size of its files; one tester saw a peak of 15.4 GB on a card of 32"),
        terms: PIXAL_TERMS,
        files: &[&PIXAL, &PIXAL_SEES, &PIXAL_DEPTH, &PIXAL_CUTS, &PIXAL_SHAPE, &PIXAL_COLOR],
    },
    Model {
        kind: Kind::Model3d,
        name: "Pixal3D (int8)",
        makes: "a mesh with PBR textures from one picture, less fine",
        vram: 8,
        ram: 16,
        speed: 1,
        cpu: false,
        only_nvidia_proven: true,
        basis: Basis::Estimate("one tester held it to 7.5 GB on a larger card, and it finished"),
        terms: PIXAL_TERMS,
        files: &[&PIXAL_INT8, &PIXAL_SEES, &PIXAL_DEPTH, &PIXAL_CUTS, &PIXAL_SHAPE, &PIXAL_COLOR],
    },
    Model {
        kind: Kind::Effects,
        name: "Stable Audio 3 medium",
        makes: "effects and ambience in stereo",
        vram: 12,
        ram: 16,
        speed: 1,
        cpu: false,
        only_nvidia_proven: false,
        basis: FROM_FILES,
        terms: STABILITY,
        files: &[&STABLE_MEDIUM, &STABLE_TEXT],
    },
    Model {
        kind: Kind::Effects,
        name: "Stable Audio 3 small (effects)",
        makes: "short effects in stereo",
        vram: 4,
        ram: 8,
        speed: 1,
        cpu: true,
        only_nvidia_proven: false,
        basis: FROM_FILES,
        terms: STABILITY,
        files: &[&STABLE_SMALL, &STABLE_TEXT],
    },
    Model {
        kind: Kind::Music,
        name: "ACE-Step 1.5 XL",
        makes: "songs and loops, 10 seconds to 10 minutes",
        vram: 24,
        ram: 32,
        speed: 2,
        cpu: false,
        only_nvidia_proven: false,
        basis: ACE_TABLE,
        terms: MIT,
        files: &[&ACE_XL_SFT, &ACE_TEXT_06, &ACE_TEXT_4, &ACE_VAE],
    },
    Model {
        kind: Kind::Music,
        name: "ACE-Step 1.5 XL Turbo",
        makes: "songs and loops, 10 seconds to 10 minutes",
        vram: 16,
        ram: 32,
        speed: 1,
        cpu: false,
        only_nvidia_proven: false,
        basis: ACE_TABLE,
        terms: MIT,
        files: &[&ACE_XL_TURBO, &ACE_TEXT_06, &ACE_TEXT_17, &ACE_VAE],
    },
    Model {
        kind: Kind::Music,
        name: "ACE-Step 1.5 Turbo (1.7B composer)",
        makes: "songs and loops, 10 seconds to 10 minutes",
        vram: 12,
        ram: 16,
        speed: 1,
        cpu: false,
        only_nvidia_proven: false,
        basis: ACE_TABLE,
        terms: MIT,
        files: &[&ACE, &ACE_TEXT_06, &ACE_TEXT_17, &ACE_VAE],
    },
    Model {
        kind: Kind::Music,
        name: "ACE-Step 1.5 Turbo",
        makes: "songs and loops, 10 seconds to 10 minutes",
        vram: 6,
        ram: 16,
        speed: 1,
        cpu: true,
        only_nvidia_proven: false,
        basis: ACE_TABLE,
        terms: MIT,
        files: &[&ACE, &ACE_TEXT_06, &ACE_VAE],
    },
];
