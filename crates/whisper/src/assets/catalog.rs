use std::env;

use crate::types::{
    AsrEngine, ModelFileSpec, ModelId, ModelSpec, SherpaEngineAsset, WindowsEngineKind,
};

const WHISPER_CPP_RELEASE: &str = "b5454";
const SHERPA_ONNX_RELEASE: &str = "v2.0.3";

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
