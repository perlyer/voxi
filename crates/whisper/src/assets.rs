use std::{
    env, fs,
    io::{self, BufReader, Write},
    net::TcpListener,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::sherpa::configure_sherpa_library_env;

const WHISPER_CPP_RELEASE: &str = "b5454";
const SHERPA_ONNX_RELEASE: &str = "v2.0.3";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AsrEngine {
    #[default]
    Universal,
    Whisper,
    GigaAm,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelId {
    // Built-in Universal GGUF engine (transcribe-cpp — zero external binaries)
    ParakeetTdtV3,
    ParakeetUltra,
    GigaAmV4RnntGguf,
    GigaAmV3RnntGguf,
    GigaAmV3CtcGguf,
    Qwen3Asr06B,
    Qwen3Asr17B,
    Canary1BV2,
    WhisperSmallGguf,
    WhisperMediumGguf,
    WhisperLargeV3TurboGguf,
    CohereTranscribe2Nano,
    CohereTranscribe2,
    SenseVoiceSmall,
    MoonshineBase,
    // Legacy Whisper.cpp external server models (kept for backwards compatibility)
    Base,
    Small,
    LargeV3Turbo,
    PodlodkaTurboRu,
    LargeV3,
    // Legacy Sherpa-ONNX GigaAM models (kept for backwards compatibility)
    GigaAmV3E2eRnnt,
    GigaAmV3E2eCtc,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ModelFileSpec {
    pub file_name: &'static str,
    pub url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct ModelSpec {
    pub id: ModelId,
    pub engine: AsrEngine,
    pub file_name: &'static str,
    pub size_mb: u64,
    pub sha256: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
}

const PARAKEET_TDT_V3_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "parakeet-tdt-0.6b-v3-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/parakeet-tdt-0.6b-v3-gguf/resolve/85ac09ea12fc4b1112fa76810059364bc6adc9de/parakeet-tdt-0.6b-v3-Q8_0.gguf",
    size_bytes: 739_508_576,
    sha256: "5859f77944efcd8eafa23a6350731960b2b55b2203df51f319665c807d802cc7",
}];

const PARAKEET_ULTRA_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "parakeet-ultra-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/parakeet-ultra-gguf/resolve/39eeb55181f0d354fd934f06e92fd8d5037fed8e/parakeet-ultra-Q8_0.gguf",
    size_bytes: 740_363_168,
    sha256: "007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59",
}];

const GIGA_AM_V4_RNNT_GGUF_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "gigaam-v4-e2e-rnnt-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/gigaam-v4-e2e-rnnt-gguf/resolve/442d9ac7b0e71f6db48ad8021600a51bf48509c8/gigaam-v4-e2e-rnnt-Q8_0.gguf",
    size_bytes: 255_076_352,
    sha256: "debd6179b9948beba5c60c0944285e577f732610dd50dee1233884e4b46e3e29",
}];

const GIGA_AM_V3_RNNT_GGUF_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "gigaam-v3-e2e-rnnt-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/gigaam-v3-e2e-rnnt-gguf/resolve/f719d70812344f4d0fb8c11c0887b190501a7465/gigaam-v3-e2e-rnnt-Q8_0.gguf",
    size_bytes: 273_724_832,
    sha256: "78d63b47723b7f8d78c6113a6ef983b5a86e2a86f6c273e1f5cb6967b1c4467a",
}];

const GIGA_AM_V3_CTC_GGUF_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "gigaam-v3-e2e-ctc-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/gigaam-v3-e2e-ctc-gguf/resolve/075dff81f843cf23d22b4ce943ffdc4dd8650cd7/gigaam-v3-e2e-ctc-Q8_0.gguf",
    size_bytes: 272_151_136,
    sha256: "9ccce4750dc813a493d96ca15ee251712bedec15ac9a02fa3d2bd732f08ae5eb",
}];

const QWEN3_ASR_06B_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "Qwen3-ASR-0.6B-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/Qwen3-ASR-0.6B-gguf/resolve/e4e16599b900eb0cb36e524514756bb92eb092b7/Qwen3-ASR-0.6B-Q8_0.gguf",
    size_bytes: 850_423_456,
    sha256: "f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8",
}];

const QWEN3_ASR_17B_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "Qwen3-ASR-1.7B-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/Qwen3-ASR-1.7B-gguf/resolve/92282af1610a2db19d66f2bef1e260f5deca782d/Qwen3-ASR-1.7B-Q8_0.gguf",
    size_bytes: 2_185_030_624,
    sha256: "9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7",
}];

const CANARY_1B_V2_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "canary-1b-v2-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/canary-1b-v2-gguf/resolve/58d13c2c0102229aad45f7e19a77ddc42b41dd9a/canary-1b-v2-Q8_0.gguf",
    size_bytes: 1_144_290_016,
    sha256: "224f83d1bc487b3303b495a7d6874912fdece93de19d1a04b550829c30a5d289",
}];

const WHISPER_SMALL_GGUF_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "whisper-small-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/whisper-small-gguf/resolve/c0214bd34be9296695486f838e0142f900803159/whisper-small-Q8_0.gguf",
    size_bytes: 269_751_136,
    sha256: "9b9c8811bbcc82a7766f0fb0925614bdacb0923b2cc630daeac17108b655b860",
}];

const WHISPER_MEDIUM_GGUF_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "whisper-medium-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/whisper-medium-gguf/resolve/ec78f06fded51aa82cde751678b78f76f78c8b7f/whisper-medium-Q8_0.gguf",
    size_bytes: 831_538_144,
    sha256: "09e6a65e7de377aa5b10bae24608bc6f8ca2ed04b3993ef10d4a02bcd9a82adf",
}];

const WHISPER_LARGE_V3_TURBO_GGUF_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "whisper-large-v3-turbo-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/whisper-large-v3-turbo-gguf/resolve/18ada752005f5fddef499256f9a458d0b37a203a/whisper-large-v3-turbo-Q8_0.gguf",
    size_bytes: 886_381_728,
    sha256: "257aa7ec9121c22c167d5e2c49e3e76b4ba0e6e27ebc13074eba0a80f8190220",
}];

const COHERE_TRANSCRIBE_2_NANO_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "cohere-transcribe-2.0-nano-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf/resolve/e964315c3683c5c767418452ccce0819f455ac11/cohere-transcribe-2.0-nano-Q8_0.gguf",
    size_bytes: 527_797_280,
    sha256: "2afb16bce03e75f2c25aefc3dbc0eaba8734a98a6ddb3bba50147d6b6fcbcd89",
}];

const COHERE_TRANSCRIBE_2_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "cohere-transcribe-2.0-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/cohere-transcribe-2.0-gguf/resolve/c5ee570b152bafdede71a08da15a10526d889209/cohere-transcribe-2.0-Q8_0.gguf",
    size_bytes: 2_352_361_856,
    sha256: "5541edf296d1c2eac72aa299d653ad750dc1161c8986e1a3df560c3f1507d9ca",
}];

const SENSE_VOICE_SMALL_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "SenseVoiceSmall-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/SenseVoiceSmall-gguf/resolve/4a08b8e900b38a977e32eb08d5d0697d6e72ba04/SenseVoiceSmall-Q8_0.gguf",
    size_bytes: 252_684_608,
    sha256: "6c759ee4c9748c9b3f7a5a60ca74f0f7e685fb9d45d1378fce7cfd62f59adf29",
}];

const MOONSHINE_BASE_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "moonshine-base-Q8_0.gguf",
    url: "https://huggingface.co/handy-computer/moonshine-base-gguf/resolve/3ef112378a8cf46ac8b278d9bfa2d15c846704b8/moonshine-base-Q8_0.gguf",
    size_bytes: 77_476_480,
    sha256: "7f0027dfd857d310b63a85ef57cadf183da712cc374f85a648f8bc18aaa2efc8",
}];

const BASE_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "ggml-base.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
    size_bytes: 147_951_465,
    sha256: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
}];

const SMALL_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "ggml-small.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin",
    size_bytes: 487_601_967,
    sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
}];

const LARGE_V3_TURBO_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "ggml-large-v3-turbo-q5_0.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin",
    size_bytes: 574_041_195,
    sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
}];

const PODLODKA_TURBO_RU_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "ggml-podlodka-turbo-q8_0.bin",
    url: "https://huggingface.co/evilfreelancer/whisper-podlodka-turbo-GGUF/resolve/main/ggml-podlodka-turbo-q8_0.bin",
    size_bytes: 874_188_075,
    sha256: "4f790d4b6f402815e902d95146f67b083330ea6d4b6baf7d9873c2ea1f48d930",
}];

const LARGE_V3_FILES: [ModelFileSpec; 1] = [ModelFileSpec {
    file_name: "ggml-large-v3-q5_0.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-q5_0.bin",
    size_bytes: 1_081_140_203,
    sha256: "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1",
}];

const GIGA_AM_RNNT_FILES: [ModelFileSpec; 4] = [
    ModelFileSpec {
        file_name: "encoder.int8.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-transducer-punct-giga-am-v3-russian-2025-12-16/resolve/main/encoder.int8.onnx",
        size_bytes: 224_570_820,
        sha256: "369f35a71bf288d3b8e0391fabd8dba5f2314088d440bca474056b7b4b6e66bf",
    },
    ModelFileSpec {
        file_name: "decoder.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-transducer-punct-giga-am-v3-russian-2025-12-16/resolve/main/decoder.onnx",
        size_bytes: 4_600_132,
        sha256: "38fc7475443ea2a26f63211ca350f73ac50fff824ab7a3876ee2bd610c53bbc4",
    },
    ModelFileSpec {
        file_name: "joiner.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-transducer-punct-giga-am-v3-russian-2025-12-16/resolve/main/joiner.onnx",
        size_bytes: 2_712_896,
        sha256: "602ff7017a93311aad34df1437c8d7f49911353c13d6eae7a6ee7b041339465c",
    },
    ModelFileSpec {
        file_name: "tokens.txt",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-transducer-punct-giga-am-v3-russian-2025-12-16/resolve/main/tokens.txt",
        size_bytes: 13_354,
        sha256: "39abae20e692998290c574e606f11a9edef2902a1995463fcff63d1490cf22b7",
    },
];

const GIGA_AM_CTC_FILES: [ModelFileSpec; 2] = [
    ModelFileSpec {
        file_name: "model.int8.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-ctc-punct-giga-am-v3-russian-2025-12-16/resolve/main/model.int8.onnx",
        size_bytes: 224_893_661,
        sha256: "d5fea8df94263c285e54b21e5774b707c707192d3bdbeffd7b1eb07fb6743b35",
    },
    ModelFileSpec {
        file_name: "tokens.txt",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-ctc-punct-giga-am-v3-russian-2025-12-16/resolve/main/tokens.txt",
        size_bytes: 2_007,
        sha256: "142de7570b3de5b3035ce111a89c228e80e6085273731d944093ddf24fa539cd",
    },
];

impl ModelId {
    pub const ALL: [Self; 22] = [
        Self::ParakeetTdtV3,
        Self::ParakeetUltra,
        Self::GigaAmV4RnntGguf,
        Self::GigaAmV3RnntGguf,
        Self::GigaAmV3CtcGguf,
        Self::Qwen3Asr06B,
        Self::Qwen3Asr17B,
        Self::Canary1BV2,
        Self::WhisperSmallGguf,
        Self::WhisperMediumGguf,
        Self::WhisperLargeV3TurboGguf,
        Self::CohereTranscribe2Nano,
        Self::CohereTranscribe2,
        Self::SenseVoiceSmall,
        Self::MoonshineBase,
        Self::Base,
        Self::Small,
        Self::LargeV3Turbo,
        Self::PodlodkaTurboRu,
        Self::LargeV3,
        Self::GigaAmV3E2eRnnt,
        Self::GigaAmV3E2eCtc,
    ];

    pub fn id_str(self) -> &'static str {
        match self {
            Self::ParakeetTdtV3 => "parakeet_tdt_v3",
            Self::ParakeetUltra => "parakeet_ultra",
            Self::GigaAmV4RnntGguf => "giga_am_v4_rnnt_gguf",
            Self::GigaAmV3RnntGguf => "giga_am_v3_rnnt_gguf",
            Self::GigaAmV3CtcGguf => "giga_am_v3_ctc_gguf",
            Self::Qwen3Asr06B => "qwen3_asr_0_6b",
            Self::Qwen3Asr17B => "qwen3_asr_1_7b",
            Self::Canary1BV2 => "canary_1b_v2",
            Self::WhisperSmallGguf => "whisper_small_gguf",
            Self::WhisperMediumGguf => "whisper_medium_gguf",
            Self::WhisperLargeV3TurboGguf => "whisper_large_v3_turbo_gguf",
            Self::CohereTranscribe2Nano => "cohere_transcribe_2_nano",
            Self::CohereTranscribe2 => "cohere_transcribe_2",
            Self::SenseVoiceSmall => "sense_voice_small",
            Self::MoonshineBase => "moonshine_base",
            Self::Base => "base",
            Self::Small => "small",
            Self::LargeV3Turbo => "large_v3_turbo",
            Self::PodlodkaTurboRu => "podlodka_turbo_ru",
            Self::LargeV3 => "large_v3",
            Self::GigaAmV3E2eRnnt => "giga_am_v3_e2e_rnnt",
            Self::GigaAmV3E2eCtc => "giga_am_v3_e2e_ctc",
        }
    }

    pub fn from_id_str(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id_str() == raw)
    }

    pub fn engine(self) -> AsrEngine {
        self.spec().engine
    }

    pub fn files(self) -> &'static [ModelFileSpec] {
        match self {
            Self::ParakeetTdtV3 => &PARAKEET_TDT_V3_FILES,
            Self::ParakeetUltra => &PARAKEET_ULTRA_FILES,
            Self::GigaAmV4RnntGguf => &GIGA_AM_V4_RNNT_GGUF_FILES,
            Self::GigaAmV3RnntGguf => &GIGA_AM_V3_RNNT_GGUF_FILES,
            Self::GigaAmV3CtcGguf => &GIGA_AM_V3_CTC_GGUF_FILES,
            Self::Qwen3Asr06B => &QWEN3_ASR_06B_FILES,
            Self::Qwen3Asr17B => &QWEN3_ASR_17B_FILES,
            Self::Canary1BV2 => &CANARY_1B_V2_FILES,
            Self::WhisperSmallGguf => &WHISPER_SMALL_GGUF_FILES,
            Self::WhisperMediumGguf => &WHISPER_MEDIUM_GGUF_FILES,
            Self::WhisperLargeV3TurboGguf => &WHISPER_LARGE_V3_TURBO_GGUF_FILES,
            Self::CohereTranscribe2Nano => &COHERE_TRANSCRIBE_2_NANO_FILES,
            Self::CohereTranscribe2 => &COHERE_TRANSCRIBE_2_FILES,
            Self::SenseVoiceSmall => &SENSE_VOICE_SMALL_FILES,
            Self::MoonshineBase => &MOONSHINE_BASE_FILES,
            Self::Base => &BASE_FILES,
            Self::Small => &SMALL_FILES,
            Self::LargeV3Turbo => &LARGE_V3_TURBO_FILES,
            Self::PodlodkaTurboRu => &PODLODKA_TURBO_RU_FILES,
            Self::LargeV3 => &LARGE_V3_FILES,
            Self::GigaAmV3E2eRnnt => &GIGA_AM_RNNT_FILES,
            Self::GigaAmV3E2eCtc => &GIGA_AM_CTC_FILES,
        }
    }

    pub fn spec(self) -> ModelSpec {
        match self {
            Self::ParakeetTdtV3 => ModelSpec {
                id: Self::ParakeetTdtV3,
                engine: AsrEngine::Universal,
                file_name: PARAKEET_TDT_V3_FILES[0].file_name,
                size_mb: 705,
                sha256: PARAKEET_TDT_V3_FILES[0].sha256,
                display_name: "Parakeet TDT 0.6B v3",
                description: "Fast multilingual model (25 langs incl. RU/EN, ~705 MB)",
            },
            Self::ParakeetUltra => ModelSpec {
                id: Self::ParakeetUltra,
                engine: AsrEngine::Universal,
                file_name: PARAKEET_ULTRA_FILES[0].file_name,
                size_mb: 706,
                sha256: PARAKEET_ULTRA_FILES[0].sha256,
                display_name: "Parakeet Ultra",
                description: "High-accuracy Parakeet 0.6B variant (25 langs incl. RU/EN, ~706 MB)",
            },
            Self::GigaAmV4RnntGguf => ModelSpec {
                id: Self::GigaAmV4RnntGguf,
                engine: AsrEngine::Universal,
                file_name: GIGA_AM_V4_RNNT_GGUF_FILES[0].file_name,
                size_mb: 243,
                sha256: GIGA_AM_V4_RNNT_GGUF_FILES[0].sha256,
                display_name: "GigaAM v4 RNN-T (GGUF)",
                description: "Latest Sber GigaAM v4 Russian + English built-in GGUF (~243 MB)",
            },
            Self::GigaAmV3RnntGguf => ModelSpec {
                id: Self::GigaAmV3RnntGguf,
                engine: AsrEngine::Universal,
                file_name: GIGA_AM_V3_RNNT_GGUF_FILES[0].file_name,
                size_mb: 261,
                sha256: GIGA_AM_V3_RNNT_GGUF_FILES[0].sha256,
                display_name: "GigaAM v3 RNN-T (GGUF)",
                description: "Sber GigaAM v3 Russian with punctuation, built-in GGUF (~261 MB)",
            },
            Self::GigaAmV3CtcGguf => ModelSpec {
                id: Self::GigaAmV3CtcGguf,
                engine: AsrEngine::Universal,
                file_name: GIGA_AM_V3_CTC_GGUF_FILES[0].file_name,
                size_mb: 260,
                sha256: GIGA_AM_V3_CTC_GGUF_FILES[0].sha256,
                display_name: "GigaAM v3 CTC (GGUF)",
                description: "Ultra-fast Sber GigaAM v3 Russian CPU model, built-in GGUF (~260 MB)",
            },
            Self::Qwen3Asr06B => ModelSpec {
                id: Self::Qwen3Asr06B,
                engine: AsrEngine::Universal,
                file_name: QWEN3_ASR_06B_FILES[0].file_name,
                size_mb: 811,
                sha256: QWEN3_ASR_06B_FILES[0].sha256,
                display_name: "Qwen3-ASR 0.6B",
                description: "Strong multilingual ASR (30 langs incl. RU/EN, ~811 MB)",
            },
            Self::Qwen3Asr17B => ModelSpec {
                id: Self::Qwen3Asr17B,
                engine: AsrEngine::Universal,
                file_name: QWEN3_ASR_17B_FILES[0].file_name,
                size_mb: 2084,
                sha256: QWEN3_ASR_17B_FILES[0].sha256,
                display_name: "Qwen3-ASR 1.7B",
                description: "Maximum-accuracy multilingual ASR (30 langs incl. RU/EN, ~2.0 GB)",
            },
            Self::Canary1BV2 => ModelSpec {
                id: Self::Canary1BV2,
                engine: AsrEngine::Universal,
                file_name: CANARY_1B_V2_FILES[0].file_name,
                size_mb: 1091,
                sha256: CANARY_1B_V2_FILES[0].sha256,
                display_name: "Canary 1B v2",
                description: "NVIDIA Canary multilingual European + RU ASR (~1.1 GB)",
            },
            Self::WhisperSmallGguf => ModelSpec {
                id: Self::WhisperSmallGguf,
                engine: AsrEngine::Universal,
                file_name: WHISPER_SMALL_GGUF_FILES[0].file_name,
                size_mb: 257,
                sha256: WHISPER_SMALL_GGUF_FILES[0].sha256,
                display_name: "Whisper Small (GGUF)",
                description: "Compact 99-language Whisper running natively (~257 MB)",
            },
            Self::WhisperMediumGguf => ModelSpec {
                id: Self::WhisperMediumGguf,
                engine: AsrEngine::Universal,
                file_name: WHISPER_MEDIUM_GGUF_FILES[0].file_name,
                size_mb: 793,
                sha256: WHISPER_MEDIUM_GGUF_FILES[0].sha256,
                display_name: "Whisper Medium (GGUF)",
                description: "Balanced 99-language Whisper running natively (~793 MB)",
            },
            Self::WhisperLargeV3TurboGguf => ModelSpec {
                id: Self::WhisperLargeV3TurboGguf,
                engine: AsrEngine::Universal,
                file_name: WHISPER_LARGE_V3_TURBO_GGUF_FILES[0].file_name,
                size_mb: 845,
                sha256: WHISPER_LARGE_V3_TURBO_GGUF_FILES[0].sha256,
                display_name: "Whisper Large v3 Turbo (GGUF)",
                description: "100-language Whisper Turbo running natively (~845 MB)",
            },
            Self::CohereTranscribe2Nano => ModelSpec {
                id: Self::CohereTranscribe2Nano,
                engine: AsrEngine::Universal,
                file_name: COHERE_TRANSCRIBE_2_NANO_FILES[0].file_name,
                size_mb: 503,
                sha256: COHERE_TRANSCRIBE_2_NANO_FILES[0].sha256,
                display_name: "Cohere Transcribe 2 Nano",
                description: "Fast 14-language English/European model (~503 MB)",
            },
            Self::CohereTranscribe2 => ModelSpec {
                id: Self::CohereTranscribe2,
                engine: AsrEngine::Universal,
                file_name: COHERE_TRANSCRIBE_2_FILES[0].file_name,
                size_mb: 2243,
                sha256: COHERE_TRANSCRIBE_2_FILES[0].sha256,
                display_name: "Cohere Transcribe 2",
                description: "Flagship 14-language English/European accuracy (~2.2 GB)",
            },
            Self::SenseVoiceSmall => ModelSpec {
                id: Self::SenseVoiceSmall,
                engine: AsrEngine::Universal,
                file_name: SENSE_VOICE_SMALL_FILES[0].file_name,
                size_mb: 241,
                sha256: SENSE_VOICE_SMALL_FILES[0].sha256,
                display_name: "SenseVoice Small",
                description: "Ultra-fast EN/ZH/JA/KO/YUE model (~241 MB)",
            },
            Self::MoonshineBase => ModelSpec {
                id: Self::MoonshineBase,
                engine: AsrEngine::Universal,
                file_name: MOONSHINE_BASE_FILES[0].file_name,
                size_mb: 74,
                sha256: MOONSHINE_BASE_FILES[0].sha256,
                display_name: "Moonshine Base",
                description: "Tiny ultra-fast English-only model (~74 MB)",
            },
            Self::Base => ModelSpec {
                id: Self::Base,
                engine: AsrEngine::Whisper,
                file_name: "ggml-base.bin",
                size_mb: 148,
                sha256: BASE_FILES[0].sha256,
                display_name: "Base",
                description: "Fastest on any CPU (~148 MB)",
            },
            Self::Small => ModelSpec {
                id: Self::Small,
                engine: AsrEngine::Whisper,
                file_name: "ggml-small.bin",
                size_mb: 488,
                sha256: SMALL_FILES[0].sha256,
                display_name: "Small",
                description: "Balanced speed and accuracy (~488 MB)",
            },
            Self::LargeV3Turbo => ModelSpec {
                id: Self::LargeV3Turbo,
                engine: AsrEngine::Whisper,
                file_name: "ggml-large-v3-turbo-q5_0.bin",
                size_mb: 574,
                sha256: LARGE_V3_TURBO_FILES[0].sha256,
                display_name: "Large v3 Turbo",
                description: "Best multilingual balance for Metal / CUDA (~574 MB)",
            },
            Self::PodlodkaTurboRu => ModelSpec {
                id: Self::PodlodkaTurboRu,
                engine: AsrEngine::Whisper,
                file_name: "ggml-podlodka-turbo-q8_0.bin",
                size_mb: 834,
                sha256: PODLODKA_TURBO_RU_FILES[0].sha256,
                display_name: "Podlodka Turbo RU",
                description: "Russian fine-tune of Whisper Large v3 Turbo (~834 MB)",
            },
            Self::LargeV3 => ModelSpec {
                id: Self::LargeV3,
                engine: AsrEngine::Whisper,
                file_name: "ggml-large-v3-q5_0.bin",
                size_mb: 1031,
                sha256: LARGE_V3_FILES[0].sha256,
                display_name: "Large v3",
                description: "Full Whisper Large v3 for maximum quality (~1031 MB)",
            },
            Self::GigaAmV3E2eRnnt => ModelSpec {
                id: Self::GigaAmV3E2eRnnt,
                engine: AsrEngine::GigaAm,
                file_name: "giga-am-v3-e2e-rnnt",
                size_mb: 222,
                sha256: GIGA_AM_RNNT_FILES[0].sha256,
                display_name: "GigaAM v3 RNN-T",
                description: "Sber GigaAM v3 E2E RNN-T with punctuation (~222 MB)",
            },
            Self::GigaAmV3E2eCtc => ModelSpec {
                id: Self::GigaAmV3E2eCtc,
                engine: AsrEngine::GigaAm,
                file_name: "giga-am-v3-e2e-ctc",
                size_mb: 215,
                sha256: GIGA_AM_CTC_FILES[0].sha256,
                display_name: "GigaAM v3 CTC",
                description: "Sber GigaAM v3 E2E CTC fast Russian CPU model (~215 MB)",
            },
        }
    }

    pub fn download_url(self) -> String {
        self.files()[0].url.to_owned()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendMode {
    #[default]
    Auto,
    Cpu,
    Cuda,
    Metal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowsEngineKind {
    Cpu,
    Cuda,
}

impl WindowsEngineKind {
    pub fn asset_info(self) -> (&'static str, &'static str, u64) {
        match self {
            Self::Cpu => (
                "whisper-bin-x64.zip",
                "6ba69e3482d7826214f90a6a9c84ca07782aec1e1d0c6a7c30c994fd5d816ccb",
                9,
            ),
            Self::Cuda => (
                "whisper-bin-win-cuda-12.4.0-x64.zip",
                "afef0b881c500958921c3f5523b50e59ee2ec9b6f5cbd25b324c51ed308a957a",
                685,
            ),
        }
    }

    pub fn download_url(self) -> String {
        let (file, _, _) = self.asset_info();
        format!(
            "https://github.com/ggml-org/whisper.cpp/releases/download/{WHISPER_CPP_RELEASE}/{file}"
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SherpaEngineAsset {
    pub file_name: &'static str,
    pub sha256: &'static str,
    pub size_mb: u64,
}

impl SherpaEngineAsset {
    pub fn download_url(self) -> String {
        format!(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/{SHERPA_ONNX_RELEASE}/{}",
            self.file_name
        )
    }
}

pub fn sherpa_engine_asset() -> Option<SherpaEngineAsset> {
    match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64") => Some(SherpaEngineAsset {
            file_name: "sherpa-onnx-v2.0.3-osx-arm64-shared-no-tts.tar.bz2",
            sha256: "611aee84500fbc8a1295c05c15afeefa74380602ddc1a212e8a703cfe76981fd",
            size_mb: 20,
        }),
        ("macos", _) => Some(SherpaEngineAsset {
            file_name: "sherpa-onnx-v2.0.3-osx-universal2-shared-no-tts.tar.bz2",
            sha256: "9fa9f41b28b961a32ff538ae640dd54f7e92c3c2942d1a41728f36153e747ce5",
            size_mb: 43,
        }),
        ("windows", "x86_64") => Some(SherpaEngineAsset {
            file_name: "sherpa-onnx-v2.0.3-win-x64-shared-MT-Release-no-tts.tar.bz2",
            sha256: "e1536db1fcd1dde829f3cf26dfdbf60909aee6984983f6cd16b03b1352ac43fc",
            size_mb: 30,
        }),
        ("linux", "x86_64") => Some(SherpaEngineAsset {
            file_name: "sherpa-onnx-v2.0.3-linux-x64-shared-no-tts.tar.bz2",
            sha256: "c16987540bc90cd10bab271023b2dcfb0864892b5af74cb1c9a9c7f1c4efe3af",
            size_mb: 27,
        }),
        _ => None,
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct DownloadProgress {
    pub item: String,
    pub received_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PreflightIssue {
    pub id: String,
    pub fatal: bool,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PreflightReport {
    pub platform: String,
    pub server_path: Option<String>,
    pub can_auto_download_engine: bool,
    pub whisper_path: Option<String>,
    pub sherpa_path: Option<String>,
    pub can_auto_download_sherpa: bool,
    pub issues: Vec<PreflightIssue>,
}

#[derive(Debug)]
pub enum AssetError {
    Io(io::Error),
    Network(String),
    ChecksumMismatch { expected: String, actual: String },
    Cancelled,
    Archive(String),
}

impl std::fmt::Display for AssetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(err) => write!(f, "I/O error: {err}"),
            Self::Network(msg) => write!(f, "network error: {msg}"),
            Self::ChecksumMismatch { expected, actual } => {
                write!(f, "SHA-256 mismatch: expected {expected}, got {actual}")
            }
            Self::Cancelled => f.write_str("download cancelled"),
            Self::Archive(msg) => write!(f, "archive extraction error: {msg}"),
        }
    }
}

impl std::error::Error for AssetError {}

impl From<io::Error> for AssetError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Clone, Debug)]
pub struct WhisperAssets {
    root: PathBuf,
}

impl WhisperAssets {
    pub fn new(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn models_dir(&self) -> PathBuf {
        self.root.join("models")
    }

    pub fn managed_whisper_engine_dir(&self) -> PathBuf {
        self.root.join("engine")
    }

    pub fn managed_sherpa_engine_dir(&self) -> PathBuf {
        self.root.join("sherpa")
    }

    pub fn model_path(&self, model: ModelId) -> PathBuf {
        self.models_dir().join(model.spec().file_name)
    }

    pub fn has_model(&self, model: ModelId) -> bool {
        let base = self.model_path(model);
        match model.engine() {
            AsrEngine::Whisper | AsrEngine::Universal => {
                fs::metadata(&base).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
            }
            AsrEngine::GigaAm => model.files().iter().all(|file| {
                fs::metadata(base.join(file.file_name))
                    .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
            }),
        }
    }

    pub fn model_size_bytes(&self, model: ModelId) -> u64 {
        let path = self.model_path(model);
        if !path.exists() {
            return 0;
        }
        path_size_bytes(&path)
    }

    pub fn remove_model(&self, model: ModelId) -> io::Result<()> {
        let path = self.model_path(model);
        match model.engine() {
            AsrEngine::Whisper | AsrEngine::Universal => {
                if path.exists() {
                    fs::remove_file(&path)?;
                }
                let part = path.with_extension("part");
                if part.exists() {
                    let _ = fs::remove_file(&part);
                }
            }
            AsrEngine::GigaAm => {
                if path.exists() {
                    fs::remove_dir_all(&path)?;
                }
            }
        }
        Ok(())
    }

    pub fn remove_managed_whisper_engine(&self) -> io::Result<()> {
        let dir = self.managed_whisper_engine_dir();
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn remove_managed_sherpa_engine(&self) -> io::Result<()> {
        let dir = self.managed_sherpa_engine_dir();
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn part_files_size_bytes(&self) -> u64 {
        collect_part_files(&self.root)
            .into_iter()
            .map(|p| path_size_bytes(&p))
            .sum()
    }

    pub fn remove_part_files(&self) -> io::Result<()> {
        for path in collect_part_files(&self.root) {
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_dir() && !meta.file_type().is_symlink() {
                fs::remove_dir_all(&path)?;
            } else {
                fs::remove_file(&path)?;
            }
        }
        Ok(())
    }

    pub fn installed_models(&self) -> Vec<ModelId> {
        ModelId::ALL
            .into_iter()
            .filter(|&m| self.has_model(m))
            .collect()
    }

    pub fn find_server_binary(
        &self,
        backend: BackendMode,
        custom_path: Option<&str>,
    ) -> Option<PathBuf> {
        if let Some(custom) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
            let candidate = PathBuf::from(custom);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }

        let binary_name = server_binary_name();

        if cfg!(windows) {
            let order = match backend {
                BackendMode::Cuda => vec!["cuda", "cpu"],
                BackendMode::Cpu => vec!["cpu"],
                _ => vec!["cuda", "cpu"],
            };
            for sub in order {
                if let Some(found) =
                    find_file_recursive(&self.root.join("engine").join(sub), binary_name)
                {
                    if is_executable(&found) {
                        return Some(found);
                    }
                }
            }
        } else {
            let local_dirs = [
                self.root.join("engine").join("metal"),
                self.root.join("engine").join("bin"),
                self.root.join("engine"),
            ];
            for dir in local_dirs {
                let candidate = dir.join(binary_name);
                if is_executable(&candidate) {
                    return Some(candidate);
                }
            }
        }

        find_in_path_or_standard_dirs(binary_name)
    }

    pub fn find_sherpa_binary(&self, custom_path: Option<&str>) -> Option<PathBuf> {
        if let Some(custom) = custom_path.map(str::trim).filter(|s| !s.is_empty()) {
            let candidate = PathBuf::from(custom);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }

        let binary_name = sherpa_binary_name();
        if let Some(found) = find_file_recursive(&self.managed_sherpa_engine_dir(), binary_name) {
            if is_executable(&found) {
                return Some(found);
            }
        }

        find_in_path_or_standard_dirs(binary_name)
    }

    pub fn run_preflight(
        &self,
        engine: AsrEngine,
        backend: BackendMode,
        custom_whisper_path: Option<&str>,
        custom_sherpa_path: Option<&str>,
    ) -> PreflightReport {
        let mut issues = Vec::new();

        if engine == AsrEngine::Whisper && TcpListener::bind("127.0.0.1:0").is_err() {
            issues.push(PreflightIssue {
                id: "loopback_port".to_owned(),
                fatal: true,
                message: "Cannot bind local loopback port on 127.0.0.1. Check firewall or security software."
                    .to_owned(),
            });
        }

        #[cfg(windows)]
        {
            let sys32 = env::var_os("SystemRoot")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
                .join("System32");
            let missing_vc = ["vcruntime140.dll", "msvcp140.dll", "vcomp140.dll"]
                .into_iter()
                .filter(|dll| !sys32.join(dll).exists())
                .collect::<Vec<_>>();
            if !missing_vc.is_empty() {
                issues.push(PreflightIssue {
                    id: "vcredist".to_owned(),
                    fatal: false,
                    message: format!(
                        "Microsoft Visual C++ Redistributable 2015-2022 (x64) appears missing ({}).",
                        missing_vc.join(", ")
                    ),
                });
            }
        }

        let whisper_path = self.find_server_binary(backend, custom_whisper_path);
        let sherpa_path = self.find_sherpa_binary(custom_sherpa_path);
        let can_auto_download_sherpa = sherpa_engine_asset().is_some();

        let active_path = match engine {
            AsrEngine::Universal => Some(PathBuf::from("built-in:transcribe-cpp")),
            AsrEngine::Whisper => {
                match &whisper_path {
                    None => issues.push(PreflightIssue {
                        id: "missing_server".to_owned(),
                        fatal: true,
                        message: missing_server_hint().to_owned(),
                    }),
                    Some(path) => {
                        if let Err(reason) = probe_server_help(path) {
                            issues.push(PreflightIssue {
                                id: "server_probe_failed".to_owned(),
                                fatal: true,
                                message: format!("whisper-server failed startup probe: {reason}"),
                            });
                        }
                    }
                }
                whisper_path.clone()
            }
            AsrEngine::GigaAm => {
                match &sherpa_path {
                    None => issues.push(PreflightIssue {
                        id: "missing_sherpa".to_owned(),
                        fatal: true,
                        message: missing_sherpa_hint().to_owned(),
                    }),
                    Some(path) => {
                        if let Err(reason) = probe_sherpa_help(path) {
                            issues.push(PreflightIssue {
                                id: "sherpa_probe_failed".to_owned(),
                                fatal: true,
                                message: format!(
                                    "sherpa-onnx-offline failed startup probe: {reason}"
                                ),
                            });
                        }
                    }
                }
                sherpa_path.clone()
            }
        };

        PreflightReport {
            platform: env::consts::OS.to_owned(),
            server_path: active_path.map(|p| p.display().to_string()),
            can_auto_download_engine: match engine {
                AsrEngine::Universal => false,
                AsrEngine::Whisper => cfg!(windows),
                AsrEngine::GigaAm => can_auto_download_sherpa,
            },
            whisper_path: whisper_path.map(|p| p.display().to_string()),
            sherpa_path: sherpa_path.map(|p| p.display().to_string()),
            can_auto_download_sherpa,
            issues,
        }
    }

    pub async fn download_model<F>(
        &self,
        model: ModelId,
        cancel: Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<PathBuf, AssetError>
    where
        F: FnMut(DownloadProgress),
    {
        fs::create_dir_all(self.models_dir())?;
        let spec = model.spec();
        let target = self.model_path(model);
        let files = model.files();
        let total_expected: u64 = files.iter().map(|f| f.size_bytes).sum();

        match model.engine() {
            AsrEngine::Whisper | AsrEngine::Universal => {
                let file = &files[0];
                download_verified_file(
                    file.url,
                    &target,
                    file.sha256,
                    spec.display_name,
                    cancel,
                    &mut on_progress,
                )
                .await?;
            }
            AsrEngine::GigaAm => {
                let staging = self
                    .models_dir()
                    .join(format!("{}.downloading", spec.file_name));
                if staging.exists() {
                    let _ = fs::remove_dir_all(&staging);
                }
                fs::create_dir_all(&staging)?;

                let mut completed_bytes = 0_u64;
                for file in files {
                    let file_target = staging.join(file.file_name);
                    let item_name = spec.display_name.to_owned();
                    let base_offset = completed_bytes;
                    let res = download_verified_file(
                        file.url,
                        &file_target,
                        file.sha256,
                        &item_name,
                        Arc::clone(&cancel),
                        &mut |prog| {
                            let file_total = if prog.total_bytes > 0 {
                                prog.total_bytes
                            } else {
                                file.size_bytes
                            };
                            on_progress(DownloadProgress {
                                item: item_name.clone(),
                                received_bytes: base_offset + prog.received_bytes,
                                total_bytes: total_expected.max(base_offset + file_total),
                            });
                        },
                    )
                    .await;
                    if let Err(err) = res {
                        let _ = fs::remove_dir_all(&staging);
                        return Err(err);
                    }
                    completed_bytes += fs::metadata(&file_target)
                        .map(|m| m.len())
                        .unwrap_or(file.size_bytes);
                }

                if target.exists() {
                    fs::remove_dir_all(&target)?;
                }
                fs::rename(&staging, &target)?;
            }
        }
        Ok(target)
    }

    pub async fn download_windows_engine<F>(
        &self,
        kind: WindowsEngineKind,
        cancel: Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<PathBuf, AssetError>
    where
        F: FnMut(DownloadProgress),
    {
        let (file_name, expected_sha, _) = kind.asset_info();
        let sub = match kind {
            WindowsEngineKind::Cpu => "cpu",
            WindowsEngineKind::Cuda => "cuda",
        };
        let engine_root = self.root.join("engine").join(sub);
        fs::create_dir_all(&engine_root)?;
        let archive_path = self.root.join("engine").join(file_name);
        let url = kind.download_url();
        download_verified_file(
            &url,
            &archive_path,
            expected_sha,
            file_name,
            cancel,
            &mut on_progress,
        )
        .await?;
        let extract_archive = archive_path.clone();
        let extract_dest = engine_root.clone();
        let extract_res = tokio::task::spawn_blocking(move || {
            let res = extract_zip_safely(&extract_archive, &extract_dest);
            let _ = fs::remove_file(&extract_archive);
            res
        })
        .await
        .map_err(|e| AssetError::Archive(e.to_string()))?;
        extract_res?;
        find_file_recursive(&engine_root, server_binary_name()).ok_or_else(|| {
            AssetError::Archive("whisper-server binary not found in archive".to_owned())
        })
    }

    pub async fn download_sherpa_engine<F>(
        &self,
        cancel: Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<PathBuf, AssetError>
    where
        F: FnMut(DownloadProgress),
    {
        let asset = sherpa_engine_asset().ok_or_else(|| {
            AssetError::Archive(
                "sherpa-onnx prebuilt archive is unavailable for this OS".to_owned(),
            )
        })?;
        let sherpa_root = self.managed_sherpa_engine_dir();
        let staging_dir = sherpa_root.with_file_name("sherpa.downloading");
        let _ = fs::remove_dir_all(&staging_dir);
        fs::create_dir_all(&staging_dir)?;
        let archive_path = staging_dir.join(asset.file_name);
        let url = asset.download_url();
        let res = download_verified_file(
            &url,
            &archive_path,
            asset.sha256,
            "sherpa-onnx (GigaAM)",
            cancel,
            &mut on_progress,
        )
        .await;
        if let Err(err) = res {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(err);
        }
        let extract_archive = archive_path.clone();
        let extract_dest = staging_dir.clone();
        let extract_res = tokio::task::spawn_blocking(move || {
            extract_tar_bz2_safely(&extract_archive, &extract_dest)
        })
        .await
        .map_err(|e| AssetError::Archive(e.to_string()))?;
        if let Err(err) = extract_res {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(err);
        }
        let _ = fs::remove_file(&archive_path);
        if find_file_recursive(&staging_dir, sherpa_binary_name()).is_none() {
            let _ = fs::remove_dir_all(&staging_dir);
            return Err(AssetError::Archive(
                "sherpa-onnx-offline binary not found in archive".to_owned(),
            ));
        }
        if sherpa_root.exists() {
            fs::remove_dir_all(&sherpa_root)?;
        }
        fs::rename(&staging_dir, &sherpa_root)?;
        find_file_recursive(&sherpa_root, sherpa_binary_name()).ok_or_else(|| {
            AssetError::Archive("sherpa-onnx-offline binary not found in archive".to_owned())
        })
    }
}

const MAX_DIR_WALK_DEPTH: usize = 32;

pub fn path_size_bytes(path: &Path) -> u64 {
    path_size_bytes_bounded(path, 0)
}

fn path_size_bytes_bounded(path: &Path, depth: usize) -> u64 {
    if depth > MAX_DIR_WALK_DEPTH {
        return 0;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    if meta.is_dir() {
        let Ok(entries) = fs::read_dir(path) else {
            return 0;
        };
        return entries
            .flatten()
            .map(|entry| path_size_bytes_bounded(&entry.path(), depth + 1))
            .sum();
    }
    0
}

fn collect_part_files(dir: &Path) -> Vec<PathBuf> {
    collect_part_files_bounded(dir, 0)
}

fn collect_part_files_bounded(dir: &Path, depth: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if depth > MAX_DIR_WALK_DEPTH {
        return found;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            if path.extension().and_then(|e| e.to_str()) == Some("downloading") {
                found.push(path);
            } else {
                found.extend(collect_part_files_bounded(&path, depth + 1));
            }
        } else if ft.is_file() && path.extension().and_then(|e| e.to_str()) == Some("part") {
            found.push(path);
        }
    }
    found
}

async fn download_verified_file<F>(
    url: &str,
    target: &Path,
    expected_sha256: &str,
    item_label: &str,
    cancel: Arc<AtomicBool>,
    on_progress: &mut F,
) -> Result<(), AssetError>
where
    F: FnMut(DownloadProgress),
{
    let part = target.with_extension("part");
    let _ = fs::remove_file(&part);

    let client = reqwest::Client::builder()
        .user_agent("Voxi/0.1")
        .connect_timeout(std::time::Duration::from_secs(30))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| AssetError::Network(e.to_string()))?;

    let send_fut = client.get(url).send();
    tokio::pin!(send_fut);
    let mut response = loop {
        if cancel.load(Ordering::Acquire) {
            return Err(AssetError::Cancelled);
        }
        tokio::select! {
            res = &mut send_fut => {
                break res.map_err(|e| AssetError::Network(e.to_string()))?;
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {}
        }
    };

    if !response.status().is_success() {
        return Err(AssetError::Network(format!("HTTP {}", response.status())));
    }

    let total_bytes = response.content_length().unwrap_or(0);
    let mut file = tokio::fs::File::create(&part).await?;
    let mut hasher = Sha256::new();
    let mut received_bytes = 0_u64;
    let mut last_emit = std::time::Instant::now();
    let mut idle_elapsed = std::time::Duration::ZERO;

    loop {
        if cancel.load(Ordering::Acquire) {
            drop(file);
            let _ = fs::remove_file(&part);
            return Err(AssetError::Cancelled);
        }
        let next_chunk = tokio::select! {
            chunk = response.chunk() => {
                idle_elapsed = std::time::Duration::ZERO;
                match chunk {
                    Ok(c) => c,
                    Err(e) => {
                        drop(file);
                        let _ = fs::remove_file(&part);
                        return Err(AssetError::Network(e.to_string()));
                    }
                }
            }
            _ = tokio::time::sleep(std::time::Duration::from_millis(250)) => {
                idle_elapsed += std::time::Duration::from_millis(250);
                if idle_elapsed >= std::time::Duration::from_secs(60) {
                    drop(file);
                    let _ = fs::remove_file(&part);
                    return Err(AssetError::Network("download read timed out".to_owned()));
                }
                continue;
            }
        };
        match next_chunk {
            Some(chunk) => {
                if let Err(err) = file.write_all(&chunk).await {
                    drop(file);
                    let _ = fs::remove_file(&part);
                    return Err(err.into());
                }
                hasher.update(&chunk);
                received_bytes += chunk.len() as u64;
                if last_emit.elapsed() >= std::time::Duration::from_millis(120) {
                    on_progress(DownloadProgress {
                        item: item_label.to_owned(),
                        received_bytes,
                        total_bytes,
                    });
                    last_emit = std::time::Instant::now();
                }
            }
            None => break,
        }
    }

    on_progress(DownloadProgress {
        item: item_label.to_owned(),
        received_bytes,
        total_bytes,
    });
    file.sync_all().await?;
    drop(file);

    let actual_sha = format!("{:x}", hasher.finalize());
    if actual_sha != expected_sha256 {
        let _ = fs::remove_file(&part);
        return Err(AssetError::ChecksumMismatch {
            expected: expected_sha256.to_owned(),
            actual: actual_sha,
        });
    }

    if target.exists() {
        let _ = fs::remove_file(target);
    }
    fs::rename(&part, target)?;
    Ok(())
}

pub fn extract_zip_safely(archive_path: &Path, dest_dir: &Path) -> Result<(), AssetError> {
    let file = fs::File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| AssetError::Archive(e.to_string()))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| AssetError::Archive(e.to_string()))?;
        let rel = entry
            .enclosed_name()
            .ok_or_else(|| AssetError::Archive("unsafe path in zip archive".to_owned()))?;
        validate_rel_path(&rel)?;
        let out_path = dest_dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = fs::File::create(&out_path)?;
            io::copy(&mut entry, &mut out)?;
            out.flush()?;
        }
    }
    Ok(())
}

pub fn extract_tar_bz2_safely(archive_path: &Path, dest_dir: &Path) -> Result<(), AssetError> {
    let file = fs::File::open(archive_path)?;
    let decoder = bzip2_rs::DecoderReader::new(BufReader::new(file));
    extract_tar_reader_safely(decoder, dest_dir)
}

fn ensure_safe_dir_components(
    dest_dir: &Path,
    canon_dest: &Path,
    rel_dir: &Path,
) -> Result<PathBuf, AssetError> {
    let mut cur = dest_dir.to_path_buf();
    for comp in rel_dir.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                cur.push(seg);
                match fs::symlink_metadata(&cur) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                            return Err(AssetError::Archive(
                                "archive path traverses non-directory or symlink component"
                                    .to_owned(),
                            ));
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        fs::create_dir(&cur)?;
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            _ => {
                return Err(AssetError::Archive(
                    "unsafe path component in archive".to_owned(),
                ));
            }
        }
    }
    let canon_cur = fs::canonicalize(&cur)?;
    if !canon_cur.starts_with(canon_dest) {
        return Err(AssetError::Archive(
            "archive directory escapes destination".to_owned(),
        ));
    }
    Ok(canon_cur)
}

fn extract_tar_reader_safely<R: io::Read>(reader: R, dest_dir: &Path) -> Result<(), AssetError> {
    fs::create_dir_all(dest_dir)?;
    let canon_dest = fs::canonicalize(dest_dir)?;
    let mut archive = tar::Archive::new(reader);
    let entries = archive
        .entries()
        .map_err(|e| AssetError::Archive(e.to_string()))?;

    for item in entries {
        let mut entry = item.map_err(|e| AssetError::Archive(e.to_string()))?;
        let rel = entry
            .path()
            .map_err(|e| AssetError::Archive(e.to_string()))?
            .into_owned();
        validate_rel_path(&rel)?;
        let kind = entry.header().entry_type();

        if kind.is_dir() {
            ensure_safe_dir_components(dest_dir, &canon_dest, &rel)?;
            continue;
        }

        let Some(file_name) = rel.file_name() else {
            return Err(AssetError::Archive(
                "archive entry missing file name".to_owned(),
            ));
        };
        let parent_rel = rel.parent().unwrap_or_else(|| Path::new(""));
        let canon_parent = ensure_safe_dir_components(dest_dir, &canon_dest, parent_rel)?;
        let out_path = canon_parent.join(file_name);

        if kind.is_symlink() {
            let link_target = entry
                .link_name()
                .map_err(|e| AssetError::Archive(e.to_string()))?
                .ok_or_else(|| AssetError::Archive("missing symlink target".to_owned()))?
                .into_owned();
            validate_rel_symlink(&out_path, &canon_dest, &link_target)?;
            #[cfg(unix)]
            {
                if let Ok(existing) = fs::symlink_metadata(&out_path) {
                    if existing.file_type().is_dir() && !existing.file_type().is_symlink() {
                        return Err(AssetError::Archive(
                            "symlink cannot overwrite existing directory".to_owned(),
                        ));
                    }
                    fs::remove_file(&out_path)?;
                }
                std::os::unix::fs::symlink(&link_target, &out_path)?;
            }
            continue;
        }

        if kind.is_file() {
            if let Ok(existing) = fs::symlink_metadata(&out_path) {
                if existing.file_type().is_dir() && !existing.file_type().is_symlink() {
                    return Err(AssetError::Archive(
                        "regular file cannot overwrite existing directory".to_owned(),
                    ));
                }
                fs::remove_file(&out_path)?;
            }
            let mut opts = fs::OpenOptions::new();
            opts.write(true).create_new(true);
            let mut out = opts.open(&out_path)?;
            io::copy(&mut entry, &mut out)?;
            out.flush()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = entry.header().mode().unwrap_or(0o644);
                let is_bin = rel
                    .components()
                    .any(|c| c.as_os_str() == std::ffi::OsStr::new("bin"));
                if is_bin || (mode & 0o111 != 0) {
                    out.set_permissions(fs::Permissions::from_mode(0o755))?;
                }
            }
        }
    }

    Ok(())
}

fn validate_rel_path(rel: &Path) -> Result<(), AssetError> {
    if rel.components().any(|c| {
        matches!(
            c,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        )
    }) {
        return Err(AssetError::Archive("path traversal rejected".to_owned()));
    }
    Ok(())
}

fn validate_rel_symlink(out_path: &Path, dest_dir: &Path, target: &Path) -> Result<(), AssetError> {
    if target.is_absolute() {
        return Err(AssetError::Archive(
            "absolute symlink target rejected".to_owned(),
        ));
    }
    let parent = out_path.parent().unwrap_or(dest_dir);
    let mut normalized = PathBuf::new();
    for component in parent.join(target).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    return Err(AssetError::Archive(
                        "symlink escapes destination".to_owned(),
                    ));
                }
            }
            other => normalized.push(other),
        }
    }
    if !normalized.starts_with(dest_dir) {
        return Err(AssetError::Archive(
            "symlink escapes destination".to_owned(),
        ));
    }
    Ok(())
}

fn server_binary_name() -> &'static str {
    if cfg!(windows) {
        "whisper-server.exe"
    } else {
        "whisper-server"
    }
}

fn sherpa_binary_name() -> &'static str {
    if cfg!(windows) {
        "sherpa-onnx-offline.exe"
    } else {
        "sherpa-onnx-offline"
    }
}

fn find_in_path_or_standard_dirs(binary_name: &str) -> Option<PathBuf> {
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            if !dir.is_absolute() {
                continue;
            }
            let candidate = dir.join(binary_name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }

    for dir in standard_platform_bin_dirs() {
        let candidate = dir.join(binary_name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }

    None
}

fn standard_platform_bin_dirs() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        vec![
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]
    } else if cfg!(target_os = "linux") {
        let mut dirs = vec![PathBuf::from("/usr/local/bin"), PathBuf::from("/usr/bin")];
        if let Some(home) = env::var_os("HOME") {
            dirs.push(PathBuf::from(home).join(".local/bin"));
        }
        dirs
    } else {
        Vec::new()
    }
}

fn missing_server_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "whisper-server not found. Install via Homebrew: `brew install whisper-cpp`, or specify its path in Settings."
    } else if cfg!(windows) {
        "whisper-server.exe not found. Click 'Download Whisper Engine' in Settings."
    } else {
        "whisper-server not found. Install whisper.cpp and ensure `whisper-server` is in PATH (or set its path in Settings)."
    }
}

fn missing_sherpa_hint() -> &'static str {
    "sherpa-onnx-offline not found. Click 'Download sherpa-onnx' in Settings or specify its path."
}

fn run_command_output_with_timeout(
    mut cmd: Command,
    timeout: std::time::Duration,
) -> Result<(std::process::ExitStatus, Vec<u8>, Vec<u8>), String> {
    use std::io::Read;
    use std::process::Stdio;
    use std::time::Instant;

    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stdout_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = stdout_pipe {
            let _ = pipe.take(1024 * 1024).read_to_end(&mut buf);
        }
        buf
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(pipe) = stderr_pipe {
            let _ = pipe.take(1024 * 1024).read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stdout = stdout_reader.join().unwrap_or_default();
                let stderr = stderr_reader.join().unwrap_or_default();
                return Ok((status, stdout, stderr));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stdout_reader.join();
                    let _ = stderr_reader.join();
                    return Err(format!("timed out after {}s", timeout.as_secs()));
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(err.to_string());
            }
        }
    }
}

fn probe_server_help(path: &Path) -> Result<(), String> {
    let mut cmd = Command::new(path);
    cmd.arg("--help");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let (status, _stdout, stderr_bytes) =
        run_command_output_with_timeout(cmd, std::time::Duration::from_secs(5))?;
    if status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        let code = status
            .code()
            .map_or_else(|| "signal".to_owned(), |c| c.to_string());
        Err(format!("exit {code} {}", stderr.trim()))
    }
}

fn probe_sherpa_help(path: &Path) -> Result<(), String> {
    let mut cmd = Command::new(path);
    configure_sherpa_library_env(&mut cmd, path);
    cmd.arg("--help");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let (status, stdout_bytes, stderr_bytes) =
        run_command_output_with_timeout(cmd, std::time::Duration::from_secs(5))?;
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&stdout_bytes),
        String::from_utf8_lossy(&stderr_bytes)
    );
    if status.success() || combined.contains("Usage:") {
        Ok(())
    } else {
        let code = status
            .code()
            .map_or_else(|| "signal".to_owned(), |c| c.to_string());
        Err(format!("exit {code} {}", combined.trim()))
    }
}

fn is_executable(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

fn find_file_recursive(dir: &Path, target_name: &str) -> Option<PathBuf> {
    find_file_recursive_bounded(dir, target_name, 0)
}

fn find_file_recursive_bounded(dir: &Path, target_name: &str, depth: usize) -> Option<PathBuf> {
    if depth > MAX_DIR_WALK_DEPTH {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            if let Some(found) = find_file_recursive_bounded(&path, target_name, depth + 1) {
                return Some(found);
            }
        } else if ft.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(target_name))
        {
            return Some(path);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_catalog_has_valid_64_char_sha256_hashes() {
        for model in ModelId::ALL {
            let spec = model.spec();
            assert_eq!(spec.sha256.len(), 64);
            assert!(spec.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(model.download_url().starts_with("https://huggingface.co/"));
            for file in model.files() {
                assert_eq!(file.sha256.len(), 64);
                assert!(file.sha256.chars().all(|c| c.is_ascii_hexdigit()));
                assert!(file.url.starts_with("https://huggingface.co/"));
                assert!(file.size_bytes > 0);
            }
        }
    }

    #[test]
    fn finds_and_removes_single_and_multifile_models() {
        let tmp = tempfile::tempdir().unwrap();
        let assets = WhisperAssets::new(tmp.path());
        assert!(assets.installed_models().is_empty());

        fs::create_dir_all(assets.models_dir()).unwrap();
        fs::write(assets.model_path(ModelId::Base), b"ggml").unwrap();
        fs::write(assets.model_path(ModelId::Small), b"").unwrap();

        let ctc_dir = assets.model_path(ModelId::GigaAmV3E2eCtc);
        fs::create_dir_all(&ctc_dir).unwrap();
        fs::write(ctc_dir.join("model.int8.onnx"), b"onnx").unwrap();
        assert!(!assets.has_model(ModelId::GigaAmV3E2eCtc));
        fs::write(ctc_dir.join("tokens.txt"), b"tok").unwrap();

        assert_eq!(
            assets.installed_models(),
            vec![ModelId::Base, ModelId::GigaAmV3E2eCtc]
        );
        assert_eq!(assets.model_size_bytes(ModelId::Base), 4);
        assert_eq!(assets.model_size_bytes(ModelId::GigaAmV3E2eCtc), 7);

        assets.remove_model(ModelId::GigaAmV3E2eCtc).unwrap();
        assert!(!assets.has_model(ModelId::GigaAmV3E2eCtc));
        assert_eq!(assets.installed_models(), vec![ModelId::Base]);
    }

    #[test]
    fn zip_slip_entries_are_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("evil.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            writer.start_file("../escape.txt", opts).unwrap();
            writer.write_all(b"nope").unwrap();
            writer.finish().unwrap();
        }
        let dest = tmp.path().join("out");
        fs::create_dir_all(&dest).unwrap();
        assert!(extract_zip_safely(&zip_path, &dest).is_err());
    }

    #[test]
    fn rejects_symlink_and_path_traversal_validation() {
        let dest = Path::new("/tmp/voxi-test-root");
        assert!(validate_rel_path(Path::new("../outside")).is_err());
        assert!(validate_rel_symlink(
            &dest.join("bin/lib.dylib"),
            dest,
            Path::new("../../outside.dylib")
        )
        .is_err());
        assert!(validate_rel_symlink(
            &dest.join("lib/liba.dylib"),
            dest,
            Path::new("liba.1.dylib")
        )
        .is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn tar_four_entry_symlink_slip_attack_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let outside = tmp.path().join("outside.txt");
        fs::write(&outside, b"original").unwrap();
        let dest = tmp.path().join("dest");
        fs::create_dir_all(&dest).unwrap();

        let mut tar_bytes = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_bytes);

            let mut dir_hdr = tar::Header::new_gnu();
            dir_hdr.set_entry_type(tar::EntryType::Directory);
            dir_hdr.set_size(0);
            dir_hdr.set_mode(0o755);
            dir_hdr.set_cksum();
            builder
                .append_data(&mut dir_hdr, "a/b/c", io::empty())
                .unwrap();

            let mut link1 = tar::Header::new_gnu();
            link1.set_entry_type(tar::EntryType::Symlink);
            link1.set_size(0);
            link1.set_mode(0o777);
            builder
                .append_link(&mut link1, "a/b/c/d", "../../..")
                .unwrap();

            let mut link2 = tar::Header::new_gnu();
            link2.set_entry_type(tar::EntryType::Symlink);
            link2.set_size(0);
            link2.set_mode(0o777);
            builder
                .append_link(&mut link2, "a/b/c/d/evil", "../outside.txt")
                .unwrap();

            let payload = b"PWNED";
            let mut file_hdr = tar::Header::new_gnu();
            file_hdr.set_entry_type(tar::EntryType::Regular);
            file_hdr.set_size(payload.len() as u64);
            file_hdr.set_mode(0o755);
            file_hdr.set_cksum();
            builder
                .append_data(&mut file_hdr, "evil", &payload[..])
                .unwrap();
            builder.finish().unwrap();
        }

        assert!(extract_tar_reader_safely(io::Cursor::new(tar_bytes), &dest).is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"original");
    }

    #[test]
    fn part_files_size_and_removal_handle_downloading_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let assets = WhisperAssets::new(tmp.path());
        fs::create_dir_all(assets.models_dir()).unwrap();
        fs::write(assets.models_dir().join("model.gguf.part"), vec![1u8; 100]).unwrap();
        let dl_dir = assets.models_dir().join("giga_am.downloading");
        fs::create_dir_all(&dl_dir).unwrap();
        fs::write(dl_dir.join("encoder.onnx"), vec![2u8; 250]).unwrap();

        assert_eq!(assets.part_files_size_bytes(), 350);
        assets.remove_part_files().unwrap();
        assert_eq!(assets.part_files_size_bytes(), 0);
        assert!(!dl_dir.exists());
        assert!(!assets.models_dir().join("model.gguf.part").exists());
    }

    #[cfg(unix)]
    #[test]
    fn directory_walks_skip_symlink_cycles() {
        let tmp = tempfile::tempdir().unwrap();
        let sub = tmp.path().join("sub");
        fs::create_dir_all(&sub).unwrap();
        std::os::unix::fs::symlink(tmp.path(), sub.join("loop")).unwrap();

        assert!(collect_part_files(tmp.path()).is_empty());
        assert!(find_file_recursive(tmp.path(), "nonexistent.bin").is_none());
        assert_eq!(path_size_bytes(tmp.path()), 0);
    }
}
