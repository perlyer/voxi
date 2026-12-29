use crate::types::{DiarizationModelKind, DiarizationModelSpec};

pub const DIARIZATION_MODELS: &[DiarizationModelSpec] = &[
    DiarizationModelSpec {
        id: "pyannote_seg_3_0_int8",
        kind: DiarizationModelKind::Segmentation,
        display_name: "Pyannote Segmentation 3.0 (INT8)",
        size_mb: 2,
        file_name: "model.int8.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-pyannote-segmentation-3-0/resolve/main/model.int8.onnx",
        sha256: None,
        is_archive: false,
        description: "Ultra-fast quantized speaker segmentation (~2 MB)",
    },
    DiarizationModelSpec {
        id: "pyannote_seg_3_0",
        kind: DiarizationModelKind::Segmentation,
        display_name: "Pyannote Segmentation 3.0 (FP32)",
        size_mb: 6,
        file_name: "model.onnx",
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-pyannote-segmentation-3-0/resolve/main/model.onnx",
        sha256: None,
        is_archive: false,
        description: "Full-precision Pyannote 3.0 segmentation (~6 MB)",
    },
    DiarizationModelSpec {
        id: "reverb_diarization_v1",
        kind: DiarizationModelKind::Segmentation,
        display_name: "Rev AI Reverb Diarization v1",
        size_mb: 10,
        file_name: "sherpa-onnx-reverb-diarization-v1.tar.bz2",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-reverb-diarization-v1.tar.bz2",
        sha256: None,
        is_archive: true,
        description: "Rev AI speaker segmentation model (~10 MB)",
    },
    DiarizationModelSpec {
        id: "3dspeaker_eres2net",
        kind: DiarizationModelKind::Embedding,
        display_name: "3D-Speaker ERes2Net Base",
        size_mb: 39,
        file_name: "3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx",
        sha256: Some("1a331345f04805badbb495c775a6ddffcdd1a732567d5ec8b3d5749e3c7a5e4b"),
        is_archive: false,
        description: "Balanced multilingual voice embedding extractor (~39 MB)",
    },
    DiarizationModelSpec {
        id: "nemo_titanet_small",
        kind: DiarizationModelKind::Embedding,
        display_name: "NVIDIA NeMo TitaNet Small",
        size_mb: 40,
        file_name: "nemo_en_titanet_small.onnx",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/nemo_en_titanet_small.onnx",
        sha256: Some("ad4a1802485d8b34c722d2a9d04249662f2ece5d28a7a039063ca22f515a789e"),
        is_archive: false,
        description: "Fast accurate speaker verification embeddings (~40 MB)",
    },
    DiarizationModelSpec {
        id: "wespeaker_resnet34",
        kind: DiarizationModelKind::Embedding,
        display_name: "WeSpeaker VoxCeleb ResNet34",
        size_mb: 26,
        file_name: "wespeaker_en_voxceleb_resnet34.onnx",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/wespeaker_en_voxceleb_resnet34.onnx",
        sha256: None,
        is_archive: false,
        description: "Lightweight ResNet34 embedding model (~26 MB)",
    },
];

pub fn find_diarization_model(id: &str) -> Option<&'static DiarizationModelSpec> {
    let trimmed = id.trim();
    DIARIZATION_MODELS.iter().find(|m| m.id == trimmed)
}
