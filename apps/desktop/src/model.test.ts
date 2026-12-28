import { describe, expect, it } from "vitest";

import {
  DEFAULT_AI_SETTINGS,
  DEFAULT_SCREEN_CAPTURE_SETTINGS,
  defaultScreenCaptureSettings,
  engineBadgeLabel,
  formatMmSs,
  formatStorageSize,
  matchProjectRule,
  parseDesktopViewState,
  screenshotImageUrl,
  type AiProjectRule,
  type DesktopViewState,
  type TranscriptTurn,
} from "./model";

function sampleState(overrides: Partial<DesktopViewState> = {}): DesktopViewState {
  return {
    revision: 1,
    stage: "ready",
    engine: {
      platform: "macos",
      server_found: true,
      server_path: "/opt/homebrew/bin/whisper-server",
      can_auto_download_engine: false,
      whisper_found: true,
      whisper_path: "/opt/homebrew/bin/whisper-server",
      sherpa_found: false,
      sherpa_path: null,
      can_auto_download_sherpa: true,
      installed_models: ["base"],
      active_model_installed: true,
      download_progress: null,
      preflight_issues: [],
    },
    settings: {
      asr_engine: "whisper",
      model_id: "base",
      backend: "auto",
      language: "auto",
      transcription_mode: "live",
      custom_vocabulary: [],
      custom_binary_path: null,
      custom_sherpa_path: null,
      ui_language: "ru",
      ai: DEFAULT_AI_SETTINGS,
    },
    recording: null,
    processing: null,
    recordings: [],
    selected_conversation_id: null,
    recording_title: null,
    turns: [],
    analysis: null,
    audio_base_url: null,
    audio_tracks: { microphone: false, system: false },
    related_recordings: [],
    analyzing_conversation_id: null,
    error_message: null,
    ...overrides,
  };
}

describe("model helpers", () => {
  it("formats durations cleanly", () => {
    expect(formatMmSs(0)).toBe("00:00");
    expect(formatMmSs(65_000)).toBe("01:05");
    expect(formatMmSs(3_661_000)).toBe("1:01:01");
  });

  it("formats storage sizes cleanly", () => {
    expect(formatStorageSize(512)).toBe("512 Б");
    expect(formatStorageSize(2_048)).toBe("2 КБ");
    expect(formatStorageSize(5 * 1024 * 1024)).toBe("5.0 МБ");
  });

  it("derives engine badge label for Whisper and GigaAM states", () => {
    expect(engineBadgeLabel(sampleState())).toBe("Metal · Base");
    expect(
      engineBadgeLabel(
        sampleState({
          engine: {
            ...sampleState().engine,
            server_found: false,
          },
        }),
      ),
    ).toBe("Настроить Whisper");

    expect(
      engineBadgeLabel(
        sampleState({
          engine: {
            ...sampleState().engine,
            sherpa_found: true,
          },
          settings: {
            ...sampleState().settings,
            asr_engine: "giga_am",
            model_id: "giga_am_v3_e2e_rnnt",
          },
        }),
      ),
    ).toBe("GigaAM · v3 RNN-T");

    expect(
      engineBadgeLabel(
        sampleState({
          engine: {
            ...sampleState().engine,
            server_found: false,
          },
          settings: {
            ...sampleState().settings,
            asr_engine: "giga_am",
            model_id: "giga_am_v3_e2e_rnnt",
          },
        }),
      ),
    ).toBe("Настроить GigaAM");
  });

  it("validates incoming state payloads and applies safe defaults", () => {
    expect(parseDesktopViewState(null)).toBeNull();
    expect(parseDesktopViewState({ revision: "bad" })).toBeNull();
    const parsed = parseDesktopViewState(sampleState());
    expect(parsed).not.toBeNull();
    expect(parsed?.settings.asr_engine).toBe("whisper");
    expect(parsed?.settings.screen_capture?.mode).toBe(
      DEFAULT_SCREEN_CAPTURE_SETTINGS.mode,
    );
    expect(parsed?.screenshots).toEqual([]);
  });

  it("builds safe screenshot URLs and strips traversal segments", () => {
    expect(
      screenshotImageUrl(
        "http://127.0.0.1:9000/tok/",
        "conv-1",
        "screenshots/s_1000.jpg",
      ),
    ).toBe("http://127.0.0.1:9000/tok/conv-1/screenshots/s_1000.jpg");
    expect(
      screenshotImageUrl(
        "http://127.0.0.1:9000/tok",
        "conv-1",
        "../secret/s_1000.jpg",
      ),
    ).toBe("http://127.0.0.1:9000/tok/conv-1/secret/s_1000.jpg");
    expect(screenshotImageUrl(null, "conv-1", "screenshots/s_1000.jpg")).toBeUndefined();
  });

  it("matches project rules across full transcripts beyond turn 120 and ignores blank keywords (BUG-042)", () => {
    const rules: AiProjectRule[] = [
      {
        id: "blank-only",
        name: "Blank",
        enabled: true,
        match_keywords: ["", "   "],
        template_ids: ["summary"],
        export_folder: null,
        auto_export: false,
      },
      {
        id: "late-project",
        name: "Phoenix",
        enabled: true,
        match_keywords: ["phoenix launch"],
        template_ids: ["summary", "tasks"],
        export_folder: null,
        auto_export: false,
      },
    ];
    const turns: TranscriptTurn[] = Array.from({ length: 135 }, (_, i) => ({
      start_ms: i * 1000,
      end_ms: (i + 1) * 1000,
      speaker: "You",
      track: "microphone",
      text: i === 130 ? "Discussing phoenix" : i === 131 ? "launch checklist" : "routine update",
    }));

    expect(matchProjectRule(rules, "Weekly sync", turns)?.id).toBe("late-project");
    expect(matchProjectRule([rules[0]], "Anything", turns)).toBeNull();
  });

  it("defaults screen OCR to true on macOS and false on non-macOS platforms (BUG-043)", () => {
    expect(defaultScreenCaptureSettings("macos").ocr_enabled).toBe(true);
    expect(defaultScreenCaptureSettings("linux").ocr_enabled).toBe(false);
    expect(defaultScreenCaptureSettings("windows").ocr_enabled).toBe(false);
    expect(defaultScreenCaptureSettings(undefined).ocr_enabled).toBe(false);

    const macParsed = parseDesktopViewState(sampleState());
    expect(macParsed?.settings.screen_capture?.ocr_enabled).toBe(true);

    const winParsed = parseDesktopViewState(
      sampleState({
        engine: { ...sampleState().engine, platform: "windows" },
      }),
    );
    expect(winParsed?.settings.screen_capture?.ocr_enabled).toBe(false);

    const linuxParsed = parseDesktopViewState(
      sampleState({
        engine: { ...sampleState().engine, platform: "linux" },
      }),
    );
    expect(linuxParsed?.settings.screen_capture?.ocr_enabled).toBe(false);
  });
});
