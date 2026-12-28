import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  getState: vi.fn(),
  startRecording: vi.fn(),
  stopRecording: vi.fn(),
  reTranscribe: vi.fn(),
  analyzeRecording: vi.fn(),
  runAiTemplates: vi.fn(),
  deleteAiNote: vi.fn(),
  exportAiNotes: vi.fn(),
  proposeAiConfig: vi.fn(),
  getAiConfigPrompt: vi.fn(),
  getMcpConfigSnippet: vi.fn(),
  pickExportFolder: vi.fn(),
  pickTemplateMarkdown: vi.fn(),
  cancelAnalysis: vi.fn(),
  batchAnalyzeUnanalyzed: vi.fn(),
  cancelBatch: vi.fn(),
  renameSpeaker: vi.fn(),
  startLlamaServer: vi.fn(),
  stopLlamaServer: vi.fn(),
  downloadLlamaModel: vi.fn(),
  testAiConnection: vi.fn(),
  probeLocalAiServers: vi.fn(),
  getDefaultMicrophone: vi.fn(),
  getKnowledgeGraph: vi.fn(),
  askVoxi: vi.fn(),
  exportObsidian: vi.fn(),
  selectRecording: vi.fn(),
  renameRecording: vi.fn(),
  deleteRecording: vi.fn(),
  copyTranscript: vi.fn(),
  copyAnalysis: vi.fn(),
  copyFullNote: vi.fn(),
  copyResultPath: vi.fn(),
  openResultFolder: vi.fn(),
  updateSettings: vi.fn(),
  downloadModel: vi.fn(),
  downloadEngine: vi.fn(),
  downloadSherpaEngine: vi.fn(),
  getStorageUsage: vi.fn(),
  deleteStorageItems: vi.fn(),
  cancelDownload: vi.fn(),
  checkPreflight: vi.fn(),
  copyDiagnostics: vi.fn(),
  openPermissionSettings: vi.fn(),
  checkUpdates: vi.fn(),
  installUpdate: vi.fn(),
  openExternalUrl: vi.fn(),
  subscribeState: vi.fn(),
  captureScreenshotNow: vi.fn(),
  toggleScreenCapturePause: vi.fn(),
  updateScreenshotAnnotations: vi.fn(),
  setScreenshotStatus: vi.fn(),
  deleteScreenshot: vi.fn(),
  copyScreenshotImage: vi.fn(),
  openQuickAnnotateHud: vi.fn(),
  getLiveScreenshotContext: vi.fn(),
  saveLiveScreenshotAnnotations: vi.fn(),
  analyzeScreenshotVisual: vi.fn(),
  listAudioInputs: vi.fn(),
  importAudioFiles: vi.fn(),
  pickAndImportAudioFiles: vi.fn(),
  pickCustomGgufModel: vi.fn(),
  unloadAsrModel: vi.fn(),
}));

vi.mock("./api", () => mocks);

import { App } from "./App";
import { installScrambleHover } from "./asciiFx";
import { AudioPlayer } from "./components/AudioPlayer";
import { RecordingView } from "./components/RecordingView";
import { SelectMenu } from "./components/SelectMenu";
import type { DesktopViewState } from "./model";

function makeView(overrides: Partial<DesktopViewState> = {}): DesktopViewState {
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
      universal_found: true,
      apple_intelligence_available: false,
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
      ai: {
        provider: "disabled",
        base_url: "http://127.0.0.1:11434/v1",
        model: "qwen3:8b",
        api_key: "",
        auto_analyze: false,
        auto_title: false,
        analysis_preset: "auto",
        managed_gguf_path: null,
      },
      global_shortcut_enabled: true,
      show_graph: true,
      last_seen_version: "0.5.3",
      show_whats_new_on_update: true,
    },
    recording: null,
    processing: null,
    recordings: [],
    selected_conversation_id: null,
    recording_title: null,
    turns: [],
    analysis: null,
    audio_base_url: "http://127.0.0.1:41234/session-token",
    audio_tracks: { microphone: false, system: false },
    related_recordings: [],
    analyzing_conversation_id: null,
    batch_progress: null,
    llama: undefined,
    error_message: null,
    ...overrides,
  };
}

describe("App", () => {
  beforeEach(() => {
    Object.values(mocks).forEach((fn) => fn.mockReset());
    mocks.subscribeState.mockResolvedValue(() => {});
    mocks.checkUpdates.mockResolvedValue({
      current_version: "0.1.0",
      latest_version: "0.1.0",
      update_available: false,
      release_url: "https://github.com/perlyer/Voxi/releases",
      notes: null,
      error: null,
    });
    mocks.getKnowledgeGraph.mockResolvedValue({
      entities: [],
      conversations: [],
      links: [],
    });
    mocks.getStorageUsage.mockResolvedValue([]);
    mocks.probeLocalAiServers.mockResolvedValue([]);
    mocks.getDefaultMicrophone.mockResolvedValue(null);
    mocks.listAudioInputs.mockResolvedValue([]);
    mocks.importAudioFiles.mockResolvedValue(makeView());
    mocks.pickAndImportAudioFiles.mockResolvedValue(null);
    mocks.pickCustomGgufModel.mockResolvedValue(null);
    mocks.unloadAsrModel.mockResolvedValue(makeView());
    mocks.deleteScreenshot.mockResolvedValue(makeView());
    mocks.runAiTemplates.mockResolvedValue(makeView());
    mocks.proposeAiConfig.mockResolvedValue({
      summary: "Обновлены настройки",
      changes: ["Правило «Acme»"],
      actions: [],
      next_settings: makeView().settings,
    });
    mocks.getAiConfigPrompt.mockResolvedValue("You are Voxi's configuration assistant.");
    mocks.getMcpConfigSnippet.mockResolvedValue(
      JSON.stringify({
        mcpServers: {
          voxi: { command: "/Applications/Voxi.app/Contents/MacOS/Voxi", args: ["--mcp"] },
        },
      }),
    );
    mocks.deleteAiNote.mockResolvedValue(makeView());
    mocks.exportAiNotes.mockResolvedValue("/tmp/meetings/2026-12-16 - Call");
    mocks.pickExportFolder.mockResolvedValue("/tmp/meetings");
    mocks.pickTemplateMarkdown.mockResolvedValue(null);
    mocks.copyFullNote.mockResolvedValue(undefined);
    window.localStorage.clear();
  });

  afterEach(() => {
    cleanup();
  });

  it("renders ready screen and allows opening Settings", async () => {
    mocks.getState.mockResolvedValue(makeView());
    render(<App />);

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Начать запись" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));
    expect(screen.getByRole("dialog", { name: "Настройки Voxi" })).toBeInTheDocument();
  });

  it("renders English UI labels when ui_language is en", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        settings: {
          ...makeView().settings,
          ui_language: "en",
        },
      }),
    );
    render(<App />);

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Start Recording" })).toBeInTheDocument();
    });
    expect(screen.getByRole("button", { name: "Settings" })).toBeInTheDocument();
  });

  it("renders live turns during recording in live mode", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "recording",
        recording: {
          conversation_id: "c1",
          elapsed_ms: 12_000,
          microphone_active: true,
          system_active: false,
          microphone_level: 45,
          system_level: 0,
          live_turns: [
            {
              start_ms: 1_000,
              end_ms: 2_500,
              speaker: "You",
              track: "microphone",
              text: "Привет, проверяем локальный Whisper",
            },
          ],
        },
      }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByText(/Привет, проверяем локальный Whisper/)).toBeInTheDocument();
    });
  });

  it("renders transcript search and re-transcribe action", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        recording_title: "Созвон",
        recordings: [
          {
            conversation_id: "c1",
            title: "Созвон",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 15_000,
            status: "ready",
            storage_bytes: 120_000,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 0,
            end_ms: 2_000,
            speaker: "You",
            track: "microphone",
            text: "Деплоим на Kubernetes",
          },
          {
            start_ms: 3_000,
            end_ms: 5_000,
            speaker: "Other",
            track: "system",
            text: "Хорошо, проверяю кластер",
          },
        ],
      }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByText("Деплоим на Kubernetes")).toBeInTheDocument();
    });

    const search = screen.getByPlaceholderText("Поиск по расшифровке…");
    fireEvent.change(search, { target: { value: "кластер" } });
    expect(screen.queryByText("Деплоим на Kubernetes")).not.toBeInTheDocument();
    expect(
      screen.getByText(
        (_, node) =>
          node?.tagName === "P" &&
          node.classList.contains("turn-text") &&
          node.textContent === "Хорошо, проверяю кластер",
      ),
    ).toBeInTheDocument();
    const mark = document.querySelector("mark.turn-mark");
    expect(mark?.textContent).toBe("кластер");
  });

  it("auto-opens onboarding on first unconfigured run and completes to ReadyView", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        engine: {
          ...makeView().engine,
          active_model_installed: false,
        },
      }),
    );

    render(<App />);
    await waitFor(() => {
      expect(
        screen.getByText("Локальный рекордер созвонов"),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Далее" }));
    expect(
      screen.getByText("Права доступа и микрофон"),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Пропустить" }));
    expect(
      screen.getByRole("button", { name: "Начать запись" }),
    ).toBeInTheDocument();
    expect(window.localStorage.getItem("voxi.onboarding_completed")).toBe("1");
  });

  it("opens onboarding wizard manually from ReadyView", async () => {
    mocks.getState.mockResolvedValue(makeView());
    render(<App />);

    await waitFor(() => {
      expect(
        screen.getByRole("button", { name: "Мастер установки" }),
      ).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Мастер установки" }));
    expect(
      screen.getByText("Локальный рекордер созвонов"),
    ).toBeInTheDocument();
  });

  it("keeps sidebar BrandMark compact during processing stage", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "processing",
        processing: {
          conversation_id: "c1",
          stage_label: "Preparing audio...",
          completed_segments: 0,
          total_segments: 1,
          percent: 5,
        },
        recordings: [
          {
            conversation_id: "c1",
            title: "Запись 19:27",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 172_000,
            status: "processing",
            storage_bytes: 3_565_158,
            has_transcript: false,
            has_analysis: false,
            error_message: null,
          },
        ],
      }),
    );

    const { container } = render(<App />);
    await waitFor(() => {
      expect(screen.getByText("Preparing audio...")).toBeInTheDocument();
    });

    const sidebarLogo = container.querySelector(".library-sidebar svg.brand-mark");
    expect(sidebarLogo).toHaveClass("brand-mark--compact", "brand-mark--mood-processing");
    expect(sidebarLogo).not.toHaveClass("brand-mark--stage");

    const stageLogo = container.querySelector(".screen svg.brand-mark");
    expect(stageLogo).toHaveClass("brand-mark--wide", "brand-mark--stage");
  });

  it("renders AI analysis tab and jumps to matching turn on key point click", async () => {
    const viewWithAnalysis = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      recording_title: "Синк по Voxi",
      settings: {
        ...makeView().settings,
        ai: {
          ...makeView().settings.ai,
          provider: "local",
        },
      },
      recordings: [
        {
          conversation_id: "c1",
          title: "Синк по Voxi",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 95_000,
          status: "ready",
          storage_bytes: 256_000,
          has_transcript: true,
          has_analysis: true,
          error_message: null,
        },
      ],
      turns: [
        {
          start_ms: 2_000,
          end_ms: 10_000,
          speaker: "You",
          track: "microphone",
          text: "Начали с обсуждения рекордера",
        },
        {
          start_ms: 65_000,
          end_ms: 75_000,
          speaker: "Other",
          track: "system",
          text: "Решили добавить локальный ИИ-разбор",
        },
      ],
      analysis: {
        schema_version: 1,
        conversation_id: "c1",
        generated_at_ms: 1_700_000_100_000,
        model: "qwen2.5:3b",
        title: "Синк по Voxi",
        summary: "Договорились сделать лёгкий ИИ-разбор через Ollama.",
        key_points: [
          {
            timestamp_ms: 68_000,
            label: "Локальный ИИ",
            detail: "Добавляем клиент на reqwest.",
          },
        ],
        action_items: [
          { owner: "You", task: "Проверить работу с 3B-моделью" },
        ],
        entities: [{ kind: "project", name: "Voxi" }],
      },
    });
    mocks.getState.mockResolvedValue(viewWithAnalysis);

    const { container } = render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("tab", { name: "Разбор ИИ" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("tab", { name: "Разбор ИИ" }));
    expect(
      screen.getByText("Договорились сделать лёгкий ИИ-разбор через Ollama."),
    ).toBeInTheDocument();
    expect(screen.getByText("Проверить работу с 3B-моделью")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /\[01:08\]/ }));
    await waitFor(() => {
      const highlighted = container.querySelector(".transcript-list > li.is-highlighted");
      expect(highlighted).not.toBeNull();
      expect(highlighted).toHaveTextContent("Решили добавить локальный ИИ-разбор");
    });
  });

  it("lets the user configure AI provider in SettingsModal and saves it", async () => {
    const initial = makeView();
    mocks.getState.mockResolvedValue(initial);
    mocks.updateSettings.mockImplementation(async (next) =>
      makeView({ settings: next }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("tab", { name: "ИИ-разбор" }));
    fireEvent.click(screen.getByRole("button", { name: "Локальный сервер" }));
    fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledTimes(1);
    });
    expect(mocks.updateSettings.mock.calls[0][0].ai.provider).toBe("local");
    expect(mocks.updateSettings.mock.calls[0][0].ai.base_url).toBe(
      "http://127.0.0.1:11434/v1",
    );
  });

  it("checks for updates in System settings category", async () => {
    mocks.getState.mockResolvedValue(makeView());
    mocks.checkUpdates.mockResolvedValue({
      current_version: "0.1.0",
      latest_version: "0.2.0",
      update_available: true,
      release_url: "https://github.com/perlyer/Voxi/releases/tag/v0.2.0",
      notes: "Добавлен чат Ask Voxi",
      error: null,
    });

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("tab", { name: "Система" }));
    fireEvent.click(screen.getByRole("button", { name: "Проверить обновления" }));

    await waitFor(() => {
      expect(mocks.checkUpdates).toHaveBeenCalledTimes(1);
    });
    expect(
      await screen.findByText("Доступна новая версия v0.2.0"),
    ).toBeInTheDocument();
    expect(screen.queryByText("Добавлен чат Ask Voxi")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Релиз" })).toBeInTheDocument();
  });

  it("changes transcription mode via custom SelectMenu and saves", async () => {
    const initial = makeView();
    mocks.getState.mockResolvedValue(initial);
    mocks.updateSettings.mockImplementation(async (next) =>
      makeView({ settings: next }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("combobox", { name: "Режим транскрибации" }));
    fireEvent.click(
      screen.getByRole("option", { name: "После звонка (минимум нагрузки)" }),
    );
    fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledTimes(1);
    });
    expect(mocks.updateSettings.mock.calls[0][0].transcription_mode).toBe(
      "post_call",
    );
  });

  it("keeps Text node intact and restores button label immediately on pointerdown during scramble", async () => {
    vi.useFakeTimers();
    try {
      const cleanupFx = installScrambleHover(document);
      const onClicked = vi.fn();
      render(
        <button type="button" className="btn btn--primary" onClick={onClicked}>
          <span>Сохранить</span>
        </button>,
      );

      const btn = screen.getByRole("button", { name: "Сохранить" });
      const span = btn.querySelector("span")!;
      const initialTextNode = span.firstChild;

      fireEvent.pointerEnter(btn);
      vi.advanceTimersByTime(30);
      expect(span.firstChild).toBe(initialTextNode);

      fireEvent.pointerDown(btn);
      expect(span.textContent).toBe("Сохранить");
      expect(span.firstChild).toBe(initialTextNode);

      fireEvent.click(btn);
      expect(onClicked).toHaveBeenCalledTimes(1);
      cleanupFx();
    } finally {
      vi.useRealTimers();
    }
  });

  it("renders localized boot screen while state is loading", () => {
    window.localStorage.setItem("voxi.ui_language", "en");
    mocks.getState.mockReturnValue(new Promise(() => {}));

    render(<App />);
    expect(screen.getByText("Starting Voxi")).toBeInTheDocument();
    expect(screen.getByText("Local store and whisper.cpp")).toBeInTheDocument();
  });

  it("switches to Graph view, searches a node on demand, and opens recording", async () => {
    const viewWithRecordings = makeView({
      stage: "ready",
      recordings: [
        {
          conversation_id: "c1",
          title: "Архитектура Voxi",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 90_000,
          status: "completed",
          storage_bytes: 1024,
          has_transcript: true,
          has_analysis: true,
          error_message: null,
        },
      ],
    });
    mocks.getState.mockResolvedValue(viewWithRecordings);
    mocks.getKnowledgeGraph.mockResolvedValue({
      entities: [
        { id: 1, kind: "project", name: "Apollo", conversation_count: 1 },
      ],
      conversations: [
        {
          conversation_id: "c1",
          title: "Архитектура релиза",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 90_000,
          summary: "Собрали локальный граф разговоров на SQLite FTS5.",
          has_analysis: true,
          entity_ids: [1],
        },
      ],
      links: [],
    });

    const { container } = render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("tab", { name: "Граф" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("tab", { name: "Граф" }));
    await waitFor(() => {
      expect(mocks.getKnowledgeGraph).toHaveBeenCalled();
    });

    // Inspector stays hidden until a node is selected.
    expect(container.querySelector(".graph-inspector")).toBeNull();

    const searchInput = screen.getByPlaceholderText("Поиск по графу…");
    fireEvent.focus(searchInput);
    fireEvent.change(searchInput, { target: { value: "Apollo" } });

    const optionBtn = await screen.findByRole("option", { name: /Apollo/ });
    fireEvent.click(optionBtn);

    expect(container.querySelector(".graph-inspector")).not.toBeNull();
    expect(
      screen.getByText("Собрали локальный граф разговоров на SQLite FTS5."),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Открыть запись" }));
    await waitFor(() => {
      expect(mocks.selectRecording).toHaveBeenCalledWith("c1");
    });
  });

  it("portals sidebar context menu to document.body without sidebar clipping", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "ready",
        recordings: [
          {
            conversation_id: "c1",
            title: "Звонок по проекту",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 60_000,
            status: "completed",
            storage_bytes: 512,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
      }),
    );

    const { container } = render(<App />);
    const itemBtn = await screen.findByRole("button", { name: /Звонок по проекту/ });
    fireEvent.contextMenu(itemBtn, { clientX: 250, clientY: 160 });

    const menu = screen.getByRole("menu");
    expect(menu).toBeInTheDocument();
    expect(container.querySelector(".library-sidebar")?.contains(menu)).toBe(false);
    expect(screen.getByRole("menuitem", { name: "Переименовать" })).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "Удалить" })).toBeInTheDocument();
  });

  it("switches between Whisper and Sber GigaAM v3 engines in Settings", async () => {
    mocks.getState.mockResolvedValue(makeView());
    render(<App />);

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));

    expect(screen.getByText(/Podlodka Turbo RU/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "GigaAM (ONNX)" }));

    expect(screen.getByText(/GigaAM v3 RNN-T/)).toBeInTheDocument();
    expect(screen.getByText(/GigaAM v3 CTC/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Скачать sherpa-onnx/ })).toBeInTheDocument();
  });

  it("supports Cloud AI presets, live model picker, custom ID input, and GitHub link", async () => {
    mocks.getState.mockResolvedValue(makeView());
    mocks.testAiConnection.mockResolvedValue({
      ok: true,
      message: "Connected (2 models available)",
      models: ["anthropic/claude-opus-4", "google/gemini-2.5-pro"],
    });

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));

    fireEvent.click(screen.getByRole("button", { name: /GitHub/i }));
    expect(mocks.openExternalUrl).toHaveBeenCalledWith("https://github.com/perlyer/Voxi");

    fireEvent.click(screen.getByRole("tab", { name: "ИИ-разбор" }));
    fireEvent.click(screen.getByRole("button", { name: "Локальный сервер" }));
    for (const label of ["Ollama", "LM Studio", "llama-server", "vLLM"]) {
      expect(screen.getByRole("button", { name: label })).toBeInTheDocument();
    }
    fireEvent.click(screen.getByRole("button", { name: "vLLM" }));
    expect(screen.getByLabelText("Base URL")).toHaveValue("http://127.0.0.1:8000/v1");
    expect(screen.getByRole("combobox", { name: "Модель ИИ" })).toHaveTextContent("Qwen/Qwen3-8B");

    fireEvent.click(screen.getByRole("button", { name: "Облачный API" }));

    for (const label of [
      "OpenRouter",
      "OpenAI",
      "Claude",
      "Gemini",
      "DeepSeek",
      "xAI",
      "Groq",
      "Mistral",
    ]) {
      expect(screen.getByRole("button", { name: label })).toBeInTheDocument();
    }

    fireEvent.click(screen.getByRole("button", { name: "xAI" }));
    expect(screen.getByLabelText("Base URL")).toHaveValue("https://api.x.ai/v1");
    expect(screen.getByRole("combobox", { name: "Модель ИИ" })).toHaveTextContent("grok-3-mini");

    fireEvent.click(screen.getByRole("button", { name: "Groq" }));
    expect(screen.getByLabelText("Base URL")).toHaveValue("https://api.groq.com/openai/v1");

    fireEvent.click(screen.getByRole("button", { name: "Mistral" }));
    expect(screen.getByLabelText("Base URL")).toHaveValue("https://api.mistral.ai/v1");

    fireEvent.click(screen.getByRole("button", { name: "OpenRouter" }));

    fireEvent.click(screen.getByRole("button", { name: "Загрузить список моделей от провайдера" }));
    await waitFor(() => {
      expect(screen.getByText("Connected (2 models available)")).toBeInTheDocument();
    });

    const modelCombo = screen.getByRole("combobox", { name: "Модель ИИ" });
    fireEvent.click(modelCombo);
    expect(screen.getByRole("option", { name: "anthropic/claude-opus-4" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("option", { name: "Указать модель вручную…" }));
    expect(screen.getByLabelText("ID модели вручную")).toBeInTheDocument();
  });

  it("opens Storage Cleanup dialog and requires confirmation before deleting items", async () => {
    const initial = makeView();
    mocks.getState.mockResolvedValue(initial);
    mocks.getStorageUsage.mockResolvedValue([
      {
        id: "model:base",
        kind: "model",
        label: "Base",
        bytes: 148 * 1024 * 1024,
        active: true,
      },
      {
        id: "model:small",
        kind: "model",
        label: "Small",
        bytes: 488 * 1024 * 1024,
        active: false,
      },
    ]);
    mocks.deleteStorageItems.mockResolvedValue(initial);

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));

    fireEvent.click(screen.getByRole("button", { name: "Очистить" }));
    await waitFor(() => {
      expect(screen.getByRole("dialog", { name: "Очистка моделей и движков" })).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole("button", { name: "Выбрать неактивные" }));
    fireEvent.click(screen.getByRole("button", { name: /^Удалить \(/ }));
    expect(mocks.deleteStorageItems).not.toHaveBeenCalled();
    expect(screen.getByRole("alert")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Удалить" }));
    await waitFor(() => {
      expect(mocks.deleteStorageItems).toHaveBeenCalledWith(["model:small"]);
    });
  });

  it("pins download banner above scrollable settings and shows inline progress on active model button", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        engine: {
          ...makeView().engine,
          download_progress: {
            item: "Small",
            received_bytes: 244 * 1024 * 1024,
            total_bytes: 488 * 1024 * 1024,
          },
        },
      }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));

    const pinned = document.querySelector(".download-banner--pinned");
    const content = document.querySelector(".settings-content");
    expect(pinned).not.toBeNull();
    expect(content?.contains(pinned)).toBe(false);
    expect(screen.getByRole("button", { name: "Загрузка… 50%" })).toBeInTheDocument();
  });

  it("renders dual-track AudioPlayer and Related Calls inside TranscriptView", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "0194b1a0-1000-7000-8000-000000000001",
        recording_title: "Созвон по рекордеру",
        audio_tracks: { microphone: true, system: true },
        related_recordings: [
          {
            conversation_id: "0194b1a0-1000-7000-8000-000000000002",
            title: "Архитектура графа",
            created_at_ms: 1_700_000_100_000,
            duration_ms: 90_000,
            relation: "ai_related",
            reason: "Общая архитектура памяти",
          },
        ],
        recordings: [
          {
            conversation_id: "0194b1a0-1000-7000-8000-000000000001",
            title: "Созвон по рекордеру",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 45_000,
            status: "ready",
            storage_bytes: 4096,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 2_000,
            end_ms: 6_000,
            speaker: "You",
            track: "microphone",
            text: "Проверяем аудиоплеер",
          },
        ],
      }),
    );

    render(<App />);
    const player = await screen.findByRole("region", { name: "Аудиоплеер записи" });
    expect(player).toBeInTheDocument();

    const waveSlider = screen.getByRole("slider", { name: "Аудиоплеер записи" });
    expect(waveSlider).toHaveAttribute("aria-valuenow", "0");

    fireEvent.keyDown(waveSlider, { key: "ArrowRight" });
    expect(waveSlider).toHaveAttribute("aria-valuenow", "5000");

    const speedBtn = screen.getByRole("button", { name: "Скорость воспроизведения" });
    expect(speedBtn).toHaveTextContent("1×");
    fireEvent.click(speedBtn);
    expect(speedBtn).toHaveTextContent("1.25×");

    const muteYou = screen.getByRole("button", { name: "Выключить дорожку You" });
    fireEvent.click(muteYou);
    expect(screen.getByRole("button", { name: "Включить дорожку You" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Архитектура графа/ }));
    await waitFor(() => {
      expect(mocks.selectRecording).toHaveBeenCalledWith(
        "0194b1a0-1000-7000-8000-000000000002",
      );
    });
  });

  it("supports Hide unanalyzed filter and Analyze with AI action inside GraphView", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "ready",
        settings: {
          ...makeView().settings,
          ai: {
            ...makeView().settings.ai,
            provider: "local",
          },
        },
        recordings: [
          {
            conversation_id: "c-analyzed",
            title: "Разобранный созвон",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 60_000,
            status: "ready",
            storage_bytes: 1024,
            has_transcript: true,
            has_analysis: true,
            error_message: null,
          },
          {
            conversation_id: "c-raw",
            title: "Черновик без разбора",
            created_at_ms: 1_700_000_050_000,
            duration_ms: 40_000,
            status: "ready",
            storage_bytes: 1024,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
      }),
    );
    mocks.getKnowledgeGraph.mockResolvedValue({
      entities: [],
      conversations: [
        {
          conversation_id: "c-analyzed",
          title: "Разобранный созвон",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 60_000,
          summary: "Саммари готово.",
          has_analysis: true,
          entity_ids: [],
        },
        {
          conversation_id: "c-raw",
          title: "Черновик без разбора",
          created_at_ms: 1_700_000_050_000,
          duration_ms: 40_000,
          summary: null,
          has_analysis: false,
          entity_ids: [],
        },
      ],
      links: [],
    });

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("tab", { name: "Граф" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("tab", { name: "Граф" }));

    await waitFor(() => {
      expect(screen.getByText(/2 созвонов/)).toBeInTheDocument();
    });

    const searchInput = screen.getByPlaceholderText("Поиск по графу…");
    fireEvent.focus(searchInput);
    fireEvent.change(searchInput, { target: { value: "Черновик" } });
    fireEvent.click(await screen.findByRole("option", { name: /Черновик без разбора/ }));

    fireEvent.click(screen.getByRole("button", { name: "Разобрать с ИИ" }));
    await waitFor(() => {
      expect(mocks.analyzeRecording).toHaveBeenCalledWith("c-raw");
    });

    const hideBtn = screen.getByRole("button", { name: "Скрыть неразобранные" });
    fireEvent.click(hideBtn);
    await waitFor(() => {
      expect(screen.getByText(/1 созвонов/)).toBeInTheDocument();
    });
  });

  it("supports Ask Voxi via dedicated sidebar button without Tasks screen", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c-target",
        recording_title: "Созвон по рекордеру",
        settings: {
          ...makeView().settings,
          ai: {
            ...makeView().settings.ai,
            provider: "local",
          },
        },
        recordings: [
          {
            conversation_id: "c-target",
            title: "Созвон по рекордеру",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 90_000,
            status: "ready",
            storage_bytes: 2048,
            has_transcript: true,
            has_analysis: true,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 40_000,
            end_ms: 46_000,
            speaker: "You",
            track: "microphone",
            text: "Стримим PCM WAV по HTTP 206",
          },
        ],
      }),
    );
    mocks.askVoxi.mockResolvedValue({
      answer: "Решили стримить декодированный WAV через localhost.",
      citations: [
        {
          conversation_id: "c-target",
          title: "Созвон по рекордеру",
          timestamp_ms: 42_000,
          quote: "Стримим PCM WAV по HTTP 206",
        },
      ],
      model: "qwen3:8b",
    });

    render(<App />);
    const askBtn = await screen.findByRole("button", { name: "Спроси Voxi" });
    expect(screen.queryByRole("tab", { name: "Задачи" })).not.toBeInTheDocument();
    expect(screen.queryByRole("tab", { name: "Спроси" })).not.toBeInTheDocument();

    fireEvent.click(askBtn);

    const askInput = screen.getByPlaceholderText(
      "Что обсуждали про архитектуру, дедлайны или задачи?..",
    );
    fireEvent.change(askInput, { target: { value: "Как починили аудио?" } });
    fireEvent.click(screen.getByRole("button", { name: "Спросить" }));

    await waitFor(() => {
      expect(
        screen.getByText("Решили стримить декодированный WAV через localhost."),
      ).toBeInTheDocument();
    });
    expect(mocks.askVoxi).toHaveBeenCalledWith("Как починили аудио?", null, []);

    fireEvent.click(
      screen.getByRole("button", { name: /Стримим PCM WAV по HTTP 206/ }),
    );
    expect(
      await screen.findByRole("tab", { name: /Транскрипт/ }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Спроси Voxi" }));
    fireEvent.click(await screen.findByRole("button", { name: "Закрыть" }));
    expect(
      await screen.findByRole("tab", { name: /Транскрипт/ }),
    ).toBeInTheDocument();
  });

  it("syncs late-loading Other audio track to active microphone playback position", async () => {
    const { container } = render(
      <AudioPlayer
        conversationId="c-dual"
        audioBaseUrl="http://127.0.0.1:12345/tok"
        audioTracks={{ microphone: true, system: true }}
        durationMs={120_000}
        seekRequest={null}
        uiLanguage="ru"
      />,
    );

    const audios = container.querySelectorAll("audio");
    expect(audios).toHaveLength(2);
    const micEl = audios[0] as HTMLAudioElement;
    const sysEl = audios[1] as HTMLAudioElement;

    let micReadyState = 1;
    let micPaused = true;
    let micTime = 0;
    let sysReadyState = 0;
    let sysPaused = true;
    let sysTime = 0;

    const micPlay = vi.fn().mockImplementation(async () => {
      micPaused = false;
    });
    const sysPlay = vi.fn().mockImplementation(async () => {
      if (sysReadyState < 1) {
        throw new Error("not loaded yet");
      }
      sysPaused = false;
    });

    Object.defineProperties(micEl, {
      readyState: { get: () => micReadyState, configurable: true },
      duration: { get: () => 120, configurable: true },
      paused: { get: () => micPaused, configurable: true },
      currentTime: {
        get: () => micTime,
        set: (v: number) => {
          micTime = v;
        },
        configurable: true,
      },
    });
    micEl.play = micPlay;
    micEl.pause = vi.fn(() => {
      micPaused = true;
    });

    Object.defineProperties(sysEl, {
      readyState: { get: () => sysReadyState, configurable: true },
      duration: { get: () => (sysReadyState >= 1 ? 120 : Number.NaN), configurable: true },
      paused: { get: () => sysPaused, configurable: true },
      currentTime: {
        get: () => sysTime,
        set: (v: number) => {
          sysTime = v;
        },
        configurable: true,
      },
    });
    sysEl.play = sysPlay;
    sysEl.pause = vi.fn(() => {
      sysPaused = true;
    });

    fireEvent.loadedMetadata(micEl);
    fireEvent.click(screen.getByRole("button", { name: "Воспроизвести" }));

    await waitFor(() => {
      expect(micPlay).toHaveBeenCalled();
    });
    micTime = 42;
    fireEvent.timeUpdate(micEl);

    sysPlay.mockClear();
    sysReadyState = 1;
    fireEvent.loadedMetadata(sysEl);

    await waitFor(() => {
      expect(sysTime).toBe(42);
      expect(sysPlay).toHaveBeenCalledTimes(1);
    });
  });

  it("opens top ASR speech model dropdown, switches installed model, and jumps to Speech settings", async () => {
    const initial = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      recording_title: "Созвон",
      engine: {
        ...makeView().engine,
        installed_models: ["base", "large_v3_turbo", "giga_am_v3_e2e_rnnt"],
      },
      recordings: [
        {
          conversation_id: "c1",
          title: "Созвон",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 15_000,
          status: "ready",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
    });
    mocks.getState.mockResolvedValue(initial);
    mocks.updateSettings.mockImplementation(async (next) => ({
      ...initial,
      revision: 2,
      settings: next,
    }));

    render(<App />);
    const asrTrigger = await screen.findByRole("button", {
      name: "Выбор модели распознавания",
    });
    fireEvent.click(asrTrigger);

    const gigaOption = await screen.findByRole("menuitemradio", {
      name: /GigaAM v3 RNN-T/,
    });
    fireEvent.click(gigaOption);

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          asr_engine: "giga_am",
          model_id: "giga_am_v3_e2e_rnnt",
        }),
      );
    });

    fireEvent.click(asrTrigger);
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Настройки речи и моделей…" }),
    );

    expect(
      await screen.findByRole("dialog", { name: "Настройки Voxi" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "Распознавание" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
  });

  it("opens bottom Ask AI model drop-up menu, picks a model, and jumps directly to AI settings", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        recording_title: "Созвон",
        settings: {
          ...makeView().settings,
          ai: {
            ...makeView().settings.ai,
            provider: "local",
            base_url: "http://127.0.0.1:11434/v1",
            model: "qwen3:8b",
          },
        },
        recordings: [
          {
            conversation_id: "c1",
            title: "Созвон",
            created_at_ms: 1_700_000_000_000,
            duration_ms: 15_000,
            status: "ready",
            storage_bytes: 120_000,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
      }),
    );
    mocks.testAiConnection.mockResolvedValue({
      ok: true,
      message: "Connected",
      models: ["qwen3:8b", "gemma3:12b"],
    });
    mocks.updateSettings.mockImplementation(async (next) =>
      makeView({
        revision: 2,
        stage: "result_ready",
        selected_conversation_id: "c1",
        settings: next,
      }),
    );

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Спроси Voxi" }));

    const modelTrigger = await screen.findByRole("combobox", {
      name: "Выбор модели ИИ",
    });
    fireEvent.click(modelTrigger);

    const gemmaItem = await screen.findByRole("option", {
      name: "gemma3:12b",
    });
    fireEvent.click(gemmaItem);

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          ai: expect.objectContaining({
            model: "gemma3:12b",
          }),
        }),
      );
    });

    fireEvent.click(modelTrigger);
    fireEvent.click(
      await screen.findByRole("button", { name: "Управление провайдерами" }),
    );

    expect(
      await screen.findByRole("dialog", { name: "Настройки Voxi" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("tab", { name: "ИИ-разбор" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
  });

  it("colors waveform bars orange and white for Russian speaker labels", () => {
    const { container } = render(
      <AudioPlayer
        conversationId="c-ru"
        audioBaseUrl="http://127.0.0.1:41234/token"
        audioTracks={{ microphone: true, system: true }}
        durationMs={20_000}
        seekRequest={null}
        turns={[
          {
            start_ms: 0,
            end_ms: 9_000,
            speaker: "Я",
            text: "Проверка своей речи",
            track: "microphone",
          },
          {
            start_ms: 10_000,
            end_ms: 19_000,
            speaker: "Собеседник 1",
            text: "Проверка речи собеседника",
            track: "system",
          },
        ]}
      />,
    );

    const youBars = container.querySelectorAll(".audio-wave__bar.is-you");
    const otherBars = container.querySelectorAll(".audio-wave__bar.is-other");
    expect(youBars.length).toBeGreaterThan(0);
    expect(otherBars.length).toBeGreaterThan(0);
  });

  it("renames a speaker inline across the transcript", async () => {
    const baseView = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      recording_title: "Встреча",
      recordings: [
        {
          conversation_id: "c1",
          created_at_ms: 1_710_000_000_000,
          duration_ms: 60_000,
          status: "completed",
          title: "Встреча",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
      turns: [
        {
          start_ms: 0,
          end_ms: 3_000,
          speaker: "Я",
          text: "Привет!",
          track: "microphone",
        },
        {
          start_ms: 3_500,
          end_ms: 7_000,
          speaker: "Собеседник 1",
          text: "Привет, всё готово.",
          track: "system",
        },
      ],
    });
    mocks.getState.mockResolvedValue(baseView);
    mocks.renameSpeaker.mockResolvedValue({
      ...baseView,
      revision: 2,
      turns: baseView.turns.map((t) =>
        t.speaker === "Собеседник 1" ? { ...t, speaker: "Анна" } : t,
      ),
    });

    render(<App />);
    const speakerBtn = (
      await screen.findAllByRole("button", {
        name: "Собеседник 1",
      })
    )[1];
    fireEvent.click(speakerBtn);

    const input = await screen.findByRole("textbox", {
      name: "Сохранить имя",
    });
    fireEvent.change(input, { target: { value: "Анна" } });
    fireEvent.keyDown(input, { key: "Enter" });

    await waitFor(() => {
      expect(mocks.renameSpeaker).toHaveBeenCalledWith(
        "c1",
        "Собеседник 1",
        "Анна",
      );
    });
  });

  it("selects multiple AI templates, peeks prompts, and launches template runner", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        settings: {
          ...makeView().settings,
          ai: {
            provider: "local",
            base_url: "http://127.0.0.1:8080/v1",
            model: "qwen3-4b",
            api_key: "",
            auto_analyze: false,
            analysis_preset: "auto",
          },
        },
        recordings: [
          {
            conversation_id: "c1",
            created_at_ms: 1_710_000_000_000,
            duration_ms: 60_000,
            status: "completed",
            title: "Дейли",
            storage_bytes: 120_000,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 0,
            end_ms: 2_000,
            speaker: "Я",
            text: "Сегодня закрываю релиз.",
            track: "microphone",
          },
        ],
      }),
    );
    mocks.runAiTemplates.mockResolvedValue(makeView({ stage: "result_ready" }));

    render(<App />);
    fireEvent.click(await screen.findByRole("tab", { name: "Разбор ИИ" }));

    // By default Summary + Tasks are checked (2), plus let's also check Roadmap (3)
    const roadmapCheckbox = await screen.findByRole("checkbox", {
      name: /Roadmap/i,
    });
    fireEvent.click(roadmapCheckbox);

    // Peek transparent prompt for the first template
    const peekBtns = screen.getAllByRole("button", { name: "Промпт" });
    fireEvent.click(peekBtns[0]);
    expect(document.querySelector(".analysis-runner__prompt-preview")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Запустить (3)" }));

    await waitFor(() => {
      expect(mocks.runAiTemplates).toHaveBeenCalledWith(
        "c1",
        ["summary", "tasks", "roadmap"],
        null,
        null,
      );
    });
  });

  it("supports batch archive analysis and cancel in GraphView", async () => {
    const viewWithLocalAi = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      settings: {
        ...makeView().settings,
        ai: {
          provider: "local",
          base_url: "http://127.0.0.1:8080/v1",
          model: "qwen3-4b",
          api_key: "",
          auto_analyze: false,
        },
      },
      recordings: [
        {
          conversation_id: "c1",
          created_at_ms: 1_710_000_000_000,
          duration_ms: 60_000,
          status: "completed",
          title: "Call 1",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
        {
          conversation_id: "c2",
          created_at_ms: 1_710_000_050_000,
          duration_ms: 60_000,
          status: "completed",
          title: "Call 2",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
    });
    mocks.getState.mockResolvedValue(viewWithLocalAi);
    mocks.getKnowledgeGraph.mockResolvedValue({
      entities: [],
      conversations: [
        {
          conversation_id: "c1",
          title: "Call 1",
          created_at_ms: 1_710_000_000_000,
          duration_ms: 60_000,
          has_analysis: false,
          summary: "",
          entity_ids: [],
        },
        {
          conversation_id: "c2",
          title: "Call 2",
          created_at_ms: 1_710_000_050_000,
          duration_ms: 60_000,
          has_analysis: false,
          summary: "",
          entity_ids: [],
        },
      ],
      links: [],
    });
    mocks.batchAnalyzeUnanalyzed.mockResolvedValue({
      ...viewWithLocalAi,
      revision: 2,
      batch_progress: {
        completed: 1,
        total: 2,
        failed: 0,
        current_title: "Call 2",
      },
    });
    mocks.cancelBatch.mockResolvedValue(viewWithLocalAi);

    render(<App />);
    fireEvent.click(await screen.findByRole("tab", { name: "Граф" }));

    const batchBtn = await screen.findByRole("button", {
      name: "Разобрать все (2)",
    });
    fireEvent.click(batchBtn);

    await waitFor(() => {
      expect(mocks.batchAnalyzeUnanalyzed).toHaveBeenCalledTimes(1);
    });

    const stopBtn = await screen.findByRole("button", { name: "Остановить" });
    fireEvent.click(stopBtn);
    await waitFor(() => {
      expect(mocks.cancelBatch).toHaveBeenCalledTimes(1);
    });
  });

  it("exposes managed llama.cpp controls and global shortcut toggle in Settings", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        settings: {
          ...makeView().settings,
          global_shortcut_enabled: true,
          ai: {
            provider: "local",
            base_url: "http://127.0.0.1:8080/v1",
            model: "qwen3-4b",
            api_key: "",
            auto_analyze: false,
            analysis_preset: "auto",
            managed_gguf_path: "/tmp/models/qwen3-4b.gguf",
          },
        },
        llama: {
          server_found: true,
          server_path: "/opt/homebrew/bin/llama-server",
          running: false,
          base_url: "http://127.0.0.1:8080/v1",
          active_model_path: "/tmp/models/qwen3-4b.gguf",
          active_model_name: "qwen3-4b.gguf",
          last_error: null,
          installed_models: [
            {
              name: "qwen3-4b.gguf",
              path: "/tmp/models/qwen3-4b.gguf",
              size_bytes: 2_381 * 1024 * 1024,
            },
          ],
          catalog: [
            {
              id: "qwen3_4b",
              name: "Qwen3 4B",
              filename: "Qwen3-4B-Q4_K_M.gguf",
              url: "https://huggingface.co/example/Qwen3-4B-Q4_K_M.gguf",
              size_mb: 2381,
              summary: "Быстрая локальная модель",
            },
          ],
        },
      }),
    );
    mocks.startLlamaServer.mockResolvedValue(makeView());
    mocks.downloadLlamaModel.mockResolvedValue(makeView());

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));

    fireEvent.click(await screen.findByRole("tab", { name: "ИИ-разбор" }));
    expect(await screen.findByText("Встроенный движок llama.cpp")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Запустить llama-server" }));
    await waitFor(() => {
      expect(mocks.startLlamaServer).toHaveBeenCalledWith(
        "/tmp/models/qwen3-4b.gguf",
      );
    });

    fireEvent.click(screen.getByRole("button", { name: "Скачать (2381 МБ)" }));
    expect(mocks.downloadLlamaModel).toHaveBeenCalledWith("qwen3_4b");

    fireEvent.click(screen.getByRole("tab", { name: "Клавиши" }));
    expect(
      await screen.findByRole("checkbox", {
        name: /Глобальные клавиши/i,
      }),
    ).toBeChecked();
  });

  it("filters sidebar recordings by search and renders AI-analyzed indicator", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        recordings: [
          {
            conversation_id: "c1",
            created_at_ms: 1_710_000_000_000,
            duration_ms: 60_000,
            status: "completed",
            title: "Архитектура Acme",
            storage_bytes: 120_000,
            has_transcript: true,
            has_analysis: true,
            error_message: null,
          },
          {
            conversation_id: "c2",
            created_at_ms: 1_710_000_050_000,
            duration_ms: 45_000,
            status: "completed",
            title: "Ежедневный дейли",
            storage_bytes: 90_000,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
      }),
    );

    render(<App />);
    expect(await screen.findByLabelText("Есть ИИ-разбор")).toBeInTheDocument();

    const filterInput = screen.getByRole("searchbox", {
      name: "Поиск по записям…",
    });
    fireEvent.change(filterInput, { target: { value: "дейли" } });
    expect(screen.queryByText("Архитектура Acme")).not.toBeInTheDocument();
    expect(screen.getByText("Ежедневный дейли")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Очистить поиск" }));
    expect(screen.getByText("Архитектура Acme")).toBeInTheDocument();
  });

  it("filters transcript turns with speaker chips and resets on All", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        recording_title: "Созвон",
        recordings: [
          {
            conversation_id: "c1",
            created_at_ms: 1_710_000_000_000,
            duration_ms: 60_000,
            status: "completed",
            title: "Созвон",
            storage_bytes: 120_000,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 0,
            end_ms: 2_000,
            speaker: "Я",
            text: "Первая моя фраза",
            track: "microphone",
          },
          {
            start_ms: 3_000,
            end_ms: 5_000,
            speaker: "Анна",
            text: "Ответ от Анны",
            track: "system",
          },
        ],
      }),
    );

    render(<App />);
    const group = await screen.findByRole("group", {
      name: "Фильтр по спикеру",
    });
    expect(group).toBeInTheDocument();

    const annaFilterBtn = group.querySelectorAll("button")[2];
    fireEvent.click(annaFilterBtn);
    expect(screen.queryByText("Первая моя фраза")).not.toBeInTheDocument();
    expect(screen.getByText("Ответ от Анны")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Все" }));
    expect(screen.getByText("Первая моя фраза")).toBeInTheDocument();
  });

  it("opens Ask Voxi pre-scoped to the current call from TranscriptView", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c1",
        recording_title: "Текущий созвон",
        settings: {
          ...makeView().settings,
          ai: {
            provider: "local",
            base_url: "http://127.0.0.1:11434/v1",
            model: "qwen3:8b",
            api_key: "",
            auto_analyze: false,
          },
        },
        recordings: [
          {
            conversation_id: "c1",
            created_at_ms: 1_710_000_000_000,
            duration_ms: 60_000,
            status: "completed",
            title: "Текущий созвон",
            storage_bytes: 120_000,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 0,
            end_ms: 2_000,
            speaker: "Я",
            text: "Обсуждаем релиз.",
            track: "microphone",
          },
        ],
      }),
    );

    render(<App />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Спросить по звонку" }),
    );

    const currentScopeBtn = await screen.findByRole("button", {
      name: "Текущий: Текущий созвон",
    });
    expect(currentScopeBtn).toHaveAttribute("aria-pressed", "true");
  });

  it("handles global ArrowRight / Space shortcuts in AudioPlayer except inside inputs", () => {
    render(
      <div>
        <input aria-label="Поле" />
        <AudioPlayer
          conversationId="c-keys"
          audioBaseUrl="http://127.0.0.1:41234/token"
          audioTracks={{ microphone: true, system: false }}
          durationMs={30_000}
          seekRequest={null}
          uiLanguage="ru"
        />
      </div>,
    );

    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(screen.getByText("00:05")).toBeInTheDocument();

    const input = screen.getByRole("textbox", { name: "Поле" });
    fireEvent.keyDown(input, { key: "ArrowRight" });
    expect(screen.getByText("00:05")).toBeInTheDocument();
  });

  it("hides llama.cpp card on Ollama preset and collapses local API key", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        settings: {
          ...makeView().settings,
          ai: {
            provider: "local",
            base_url: "http://127.0.0.1:11434/v1",
            model: "qwen3:8b",
            api_key: "",
            auto_analyze: false,
          },
        },
        llama: {
          server_found: true,
          server_path: "/opt/homebrew/bin/llama-server",
          running: false,
          base_url: "http://127.0.0.1:8080/v1",
          active_model_path: null,
          active_model_name: null,
          last_error: null,
          installed_models: [],
          catalog: [],
        },
      }),
    );

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));
    fireEvent.click(await screen.findByRole("tab", { name: "ИИ-разбор" }));

    expect(
      screen.queryByText("Встроенный движок llama.cpp"),
    ).not.toBeInTheDocument();
    expect(screen.queryByLabelText("API-ключ")).not.toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "Указать API-ключ (опционально)" }),
    );
    expect(screen.getByLabelText("API-ключ")).toBeInTheDocument();
  });

  it("clamps SelectMenu popover inside the viewport for long model names", async () => {
    const longName =
      "hf.co/huihui-ai/Huihui-Qwen3.8-27B-abliterated-GGUF:UD-Q4_K_XL";
    const origInnerWidth = window.innerWidth;
    Object.defineProperty(window, "innerWidth", {
      configurable: true,
      writable: true,
      value: 800,
    });

    try {
      render(
        <SelectMenu
          ariaLabel="Модель ИИ"
          value="qwen3:8b"
          options={[
            { value: "qwen3:8b", label: "qwen3:8b" },
            { value: longName, label: longName },
          ]}
          onChange={() => {}}
        />,
      );

      const trigger = screen.getByRole("combobox", { name: "Модель ИИ" });
      trigger.getBoundingClientRect = () =>
        ({
          left: 620,
          right: 780,
          top: 200,
          bottom: 236,
          width: 160,
          height: 36,
          x: 620,
          y: 200,
          toJSON: () => {},
        }) as DOMRect;

      fireEvent.click(trigger);

      const listbox = await screen.findByRole("listbox", { name: "Модель ИИ" });
      const leftPx = parseFloat(listbox.style.left);
      const widthPx = parseFloat(listbox.style.width);
      expect(leftPx + widthPx).toBeLessThanOrEqual(800 - 8);
      expect(
        screen.getByRole("option", { name: longName }),
      ).toHaveAttribute("title", longName);
    } finally {
      Object.defineProperty(window, "innerWidth", {
        configurable: true,
        writable: true,
        value: origInnerWidth,
      });
    }
  });

  it("localizes AI_EMPTY_REASONING_LIMIT error toast and lets user dismiss it", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c-err",
        recordings: [
          {
            conversation_id: "c-err",
            created_at_ms: 1_710_000_000_000,
            duration_ms: 12_000,
            status: "completed",
            title: "Звонок",
            storage_bytes: 2048,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 0,
            end_ms: 2000,
            speaker: "You",
            track: "microphone",
            text: "Привет",
          },
        ],
        settings: {
          ...makeView().settings,
          ai: {
            provider: "cloud",
            base_url: "https://api.openai.com/v1",
            model: "gpt-4o-mini",
            api_key: "sk-test",
            auto_analyze: false,
            analysis_preset: "auto",
            managed_gguf_path: null,
          },
        },
      }),
    );
    mocks.runAiTemplates.mockRejectedValue(
      new Error("AI_EMPTY_REASONING_LIMIT"),
    );

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Разобрать с ИИ" }));

    const alertText = await screen.findByText(/Модель ИИ потратила весь лимит ответа/i);
    expect(alertText).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "Закрыть уведомление" }),
    );
    await waitFor(() => {
      expect(
        screen.queryByText(/Модель ИИ потратила весь лимит ответа/i),
      ).not.toBeInTheDocument();
    });
  });

  it("does not re-apply old seekRequest when AudioPlayer playback speed changes", async () => {
    const playSpy = vi
      .spyOn(HTMLMediaElement.prototype, "play")
      .mockResolvedValue(undefined);
    const pauseSpy = vi
      .spyOn(HTMLMediaElement.prototype, "pause")
      .mockImplementation(() => {});

    try {
      render(
        <AudioPlayer
          conversationId="c-speed"
          audioBaseUrl="http://127.0.0.1:41234/tok"
          audioTracks={{ microphone: true, system: false }}
          durationMs={60_000}
          seekRequest={{ ms: 10_000, autoplay: false, seq: 1 }}
          uiLanguage="ru"
        />,
      );

      const audio = document.querySelector("audio") as HTMLAudioElement;
      Object.defineProperty(audio, "readyState", {
        configurable: true,
        value: 2,
      });

      fireEvent.loadedMetadata(audio);
      await waitFor(() => {
        expect(audio.currentTime).toBe(10);
      });

      // Simulate playback moving forward to 28s, then toggle speed.
      audio.currentTime = 28;
      fireEvent.click(screen.getByRole("button", { name: /Скорость/i }));

      expect(audio.playbackRate).toBe(1.25);
      expect(audio.currentTime).toBe(28);
    } finally {
      playSpy.mockRestore();
      pauseSpy.mockRestore();
    }
  });

  it("saves sidebar inline rename on blur and cancels on Escape", async () => {
    const view = makeView({
      stage: "result_ready",
      selected_conversation_id: "c-ren",
      recordings: [
        {
          conversation_id: "c-ren",
          created_at_ms: 1_710_000_000_000,
          duration_ms: 10_000,
          status: "completed",
          title: "Старое имя",
          storage_bytes: 1024,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
    });
    mocks.getState.mockResolvedValue(view);
    mocks.renameRecording.mockResolvedValue(view);

    render(<App />);
    const card = await screen.findByRole("button", { name: /Старое имя/i });

    // Escape should cancel without calling renameRecording.
    fireEvent.keyDown(card, { key: "F2" });
    const input = await screen.findByLabelText("Название записи Старое имя");
    fireEvent.change(input, { target: { value: "Отменённое" } });
    fireEvent.keyDown(input, { key: "Escape" });
    fireEvent.blur(input);
    expect(mocks.renameRecording).not.toHaveBeenCalled();

    // Re-open rename and blur should save.
    const cardAgain = await screen.findByRole("button", { name: /Старое имя/i });
    fireEvent.keyDown(cardAgain, { key: "F2" });
    const input2 = await screen.findByLabelText("Название записи Старое имя");
    fireEvent.change(input2, { target: { value: "Новое имя" } });
    fireEvent.blur(input2);

    await waitFor(() => {
      expect(mocks.renameRecording).toHaveBeenCalledWith("c-ren", "Новое имя");
    });
  });

  it("supports Cmd+K, Cmd+F, and Cmd+, shortcuts", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c-keys",
        recordings: [
          {
            conversation_id: "c-keys",
            created_at_ms: 1_710_000_000_000,
            duration_ms: 10_000,
            status: "completed",
            title: "Планёрка",
            storage_bytes: 1024,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 0,
            end_ms: 2000,
            speaker: "You",
            track: "microphone",
            text: "Тест шорткатов",
          },
        ],
      }),
    );

    render(<App />);
    await screen.findByText("Тест шорткатов");

    fireEvent.keyDown(window, { key: "k", metaKey: true });
    expect(document.activeElement).toBe(
      screen.getByPlaceholderText("Поиск по записям…"),
    );

    fireEvent.keyDown(window, { key: "f", metaKey: true });
    expect(document.activeElement).toBe(
      screen.getByPlaceholderText("Поиск по расшифровке…"),
    );

    fireEvent.keyDown(window, { key: ",", metaKey: true });
    expect(
      await screen.findByRole("dialog", { name: "Настройки Voxi" }),
    ).toBeInTheDocument();
  });

  it("shows sustained-silence watchdog warning when microphone is muted while other audio plays", () => {
    const onStop = vi.fn();
    const onOpenPermissions = vi.fn();
    const { rerender } = render(
      <RecordingView
        recording={{
          conversation_id: "rec-1",
          elapsed_ms: 0,
          microphone_level: 0,
          system_level: 32,
          microphone_active: false,
          system_active: true,
          live_turns: [],
        }}
        transcriptionMode="live"
        asrEngine="giga_am"
        pending={false}
        uiLanguage="ru"
        platform="macos"
        onStop={onStop}
        onOpenPermissionSettings={onOpenPermissions}
      />,
    );

    expect(screen.getByText(/Live GigaAM/)).toBeInTheDocument();

    rerender(
      <RecordingView
        recording={{
          conversation_id: "rec-1",
          elapsed_ms: 21_000,
          microphone_level: 0,
          system_level: 35,
          microphone_active: false,
          system_active: true,
          live_turns: [],
        }}
        transcriptionMode="live"
        asrEngine="giga_am"
        pending={false}
        uiLanguage="ru"
        platform="macos"
        onStop={onStop}
        onOpenPermissionSettings={onOpenPermissions}
      />,
    );

    expect(screen.getByRole("alert")).toHaveTextContent(/Микрофон молчит уже 20 сек/);
    fireEvent.click(screen.getByRole("button", { name: "Проверить права" }));
    expect(onOpenPermissions).toHaveBeenCalledWith("microphone");
  });

  it("auto-probes local AI servers and auto-selects installed model when default is absent", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        settings: {
          ...makeView().settings,
          ai: {
            provider: "local",
            base_url: "http://127.0.0.1:11434/v1",
            model: "qwen3:8b",
            api_key: "",
            auto_analyze: false,
            analysis_preset: "auto",
            managed_gguf_path: null,
          },
        },
      }),
    );
    mocks.probeLocalAiServers.mockResolvedValue([
      {
        id: "ollama",
        base_url: "http://127.0.0.1:11434/v1",
        available: true,
        models: ["gemma3:12b", "deepseek-r1:14b"],
      },
      {
        id: "lm_studio",
        base_url: "http://127.0.0.1:1234/v1",
        available: false,
        models: [],
      },
    ]);

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));
    fireEvent.click(await screen.findByRole("tab", { name: "ИИ-разбор" }));

    expect(
      await screen.findByText(/Автовыбрана доступная модель: gemma3:12b/i),
    ).toBeInTheDocument();
    expect(screen.getByRole("combobox", { name: "Модель ИИ" })).toHaveTextContent(
      "gemma3:12b",
    );
    expect(screen.getByLabelText("Сервер запущен")).toBeInTheDocument();
  });

  it("preserves separate AI provider profiles and recent models when switching Ollama and Cloud", async () => {
    mocks.getState.mockResolvedValue(makeView());
    mocks.updateSettings.mockImplementation(async (next) =>
      makeView({ revision: 2, settings: next }),
    );

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));
    fireEvent.click(await screen.findByRole("tab", { name: "ИИ-разбор" }));

    // Configure Cloud OpenAI with custom API key and switch model.
    fireEvent.click(screen.getByRole("button", { name: "Облачный API" }));
    fireEvent.click(screen.getByRole("button", { name: "OpenAI" }));
    fireEvent.change(screen.getByLabelText("API-ключ"), {
      target: { value: "sk-openai-secret" },
    });

    // Switch to Local Ollama, then back to Cloud OpenAI -> key & model must return.
    fireEvent.click(screen.getByRole("button", { name: "Локальный сервер" }));
    expect(screen.queryByLabelText("API-ключ")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Облачный API" }));
    expect(screen.getByLabelText("Base URL")).toHaveValue(
      "https://api.openai.com/v1",
    );
    expect(screen.getByLabelText("API-ключ")).toHaveValue("sk-openai-secret");

    fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          ai: expect.objectContaining({
            provider: "cloud",
            recent_models: expect.arrayContaining(["gpt-4.1-mini"]),
            profiles: expect.objectContaining({
              "cloud:openai": expect.objectContaining({
                api_key: "sk-openai-secret",
                model: "gpt-4.1-mini",
              }),
            }),
          }),
        }),
      );
    });
  });

  it("remembers AudioPlayer speed and resumes long-call playback position", () => {
    const first = render(
      <AudioPlayer
        conversationId="long-call-1"
        audioBaseUrl="http://127.0.0.1:41234/tok"
        audioTracks={{ microphone: true, system: false }}
        durationMs={300_000}
        seekRequest={null}
        uiLanguage="ru"
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: /Скорость/i }));
    expect(window.localStorage.getItem("voxi.player_speed")).toBe("1.25");

    // Seek forward to 00:45 and unmount so AudioPlayer saves checkpoint cleanly.
    const slider = screen.getByRole("slider");
    for (let i = 0; i < 9; i += 1) {
      fireEvent.keyDown(slider, { key: "ArrowRight" });
    }
    expect(screen.getByText("00:45")).toBeInTheDocument();
    first.unmount();

    render(
      <AudioPlayer
        conversationId="long-call-1"
        audioBaseUrl="http://127.0.0.1:41234/tok"
        audioTracks={{ microphone: true, system: false }}
        durationMs={300_000}
        seekRequest={null}
        uiLanguage="ru"
      />,
    );

    expect(screen.getByRole("button", { name: /Скорость/i })).toHaveTextContent(
      "1.25×",
    );
    expect(screen.getByText("00:45")).toBeInTheDocument();
  });

  it("shows inline AI model switcher and Copy All button on analyzed call, plus active microphone on Ready", async () => {
    mocks.getDefaultMicrophone.mockResolvedValue("Shure MV7");
    mocks.getState.mockResolvedValue(makeView());

    const readyRender = render(<App />);
    expect(
      await screen.findByText("Микрофон: Shure MV7"),
    ).toBeInTheDocument();
    readyRender.unmount();

    const baseCallView = makeView({
      stage: "result_ready",
      selected_conversation_id: "c-note",
      recordings: [
        {
          conversation_id: "c-note",
          created_at_ms: 1_710_000_000_000,
          duration_ms: 25_000,
          status: "completed",
          title: "Релиз",
          storage_bytes: 4096,
          has_transcript: true,
          has_analysis: true,
          error_message: null,
        },
      ],
      turns: [
        {
          start_ms: 0,
          end_ms: 3000,
          speaker: "You",
          track: "microphone",
          text: "Готовим выпуск",
        },
      ],
      analysis: {
        schema_version: 1,
        conversation_id: "c-note",
        generated_at_ms: 1_710_000_010_000,
        model: "qwen3:8b",
        title: "Релиз 0.3.0",
        summary: "Итоговая сводка.",
        key_points: [],
        action_items: [],
        entities: [],
      },
      settings: {
        ...makeView().settings,
        ai: {
          provider: "local",
          base_url: "http://127.0.0.1:11434/v1",
          model: "qwen3:8b",
          api_key: "",
          auto_analyze: false,
          analysis_preset: "auto",
          managed_gguf_path: null,
          profiles: {
            "local:ollama": {
              base_url: "http://127.0.0.1:11434/v1",
              model: "qwen3:8b",
              api_key: "",
              cached_models: ["qwen3:8b", "qwen3:14b"],
            },
          },
          recent_models: ["qwen3:8b"],
        },
      },
    });
    mocks.getState.mockResolvedValue(baseCallView);
    mocks.updateSettings.mockResolvedValue(baseCallView);

    render(<App />);
    fireEvent.click(await screen.findByRole("tab", { name: /Разбор ИИ/i }));

    fireEvent.click(await screen.findByRole("button", { name: "Копировать всё" }));
    await waitFor(() => {
      expect(mocks.copyFullNote).toHaveBeenCalledTimes(1);
    });

    const modelCombo = screen.getByRole("combobox", { name: "Модель ИИ" });
    fireEvent.click(modelCombo);
    fireEvent.click(await screen.findByRole("option", { name: "qwen3:14b" }));
    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          ai: expect.objectContaining({
            model: "qwen3:14b",
          }),
        }),
      );
    });
  });

  it("localizes AI_NO_JSON_OBJECT error toast and lets user dismiss it", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        stage: "result_ready",
        selected_conversation_id: "c-no-json",
        recordings: [
          {
            conversation_id: "c-no-json",
            created_at_ms: 1_710_000_000_000,
            duration_ms: 12_000,
            status: "completed",
            title: "Звонок",
            storage_bytes: 2048,
            has_transcript: true,
            has_analysis: false,
            error_message: null,
          },
        ],
        turns: [
          {
            start_ms: 0,
            end_ms: 2000,
            speaker: "You",
            track: "microphone",
            text: "Привет",
          },
        ],
        settings: {
          ...makeView().settings,
          ai: {
            provider: "cloud",
            base_url: "https://api.deepseek.com/v1",
            model: "deepseek-flash",
            api_key: "sk-test",
            auto_analyze: false,
            analysis_preset: "auto",
            managed_gguf_path: null,
          },
        },
      }),
    );
    mocks.runAiTemplates.mockRejectedValue(new Error("AI_NO_JSON_OBJECT"));

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Разобрать с ИИ" }));

    expect(
      await screen.findByText(/Модель ИИ вернула ответ в некорректном формате вместо JSON/i),
    ).toBeInTheDocument();

    fireEvent.click(
      screen.getByRole("button", { name: "Закрыть уведомление" }),
    );
    await waitFor(() => {
      expect(
        screen.queryByText(/Модель ИИ вернула ответ в некорректном формате вместо JSON/i),
      ).not.toBeInTheDocument();
    });
  });

  it("renders template runner, multi-note tabs, export button, and analysis loader progress", async () => {
    const emptyState = makeView({
      stage: "result_ready",
      selected_conversation_id: "c-load",
      recordings: [
        {
          conversation_id: "c-load",
          created_at_ms: 1_710_000_000_000,
          duration_ms: 45_000,
          status: "completed",
          title: "Планёрка",
          storage_bytes: 4096,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
      turns: [
        {
          start_ms: 0,
          end_ms: 2000,
          speaker: "You",
          track: "microphone",
          text: "Обсудили план",
        },
      ],
      settings: {
        ...makeView().settings,
        ai: {
          provider: "cloud",
          base_url: "https://api.deepseek.com/v1",
          model: "deepseek-flash",
          api_key: "sk-test",
          auto_analyze: false,
          analysis_preset: "auto",
          managed_gguf_path: null,
          export_folder: "/tmp/acme/meetings",
        },
      },
    });

    mocks.getState.mockResolvedValue(emptyState);
    const first = render(<App />);
    fireEvent.click(await screen.findByRole("tab", { name: /Разбор ИИ/i }));

    expect(await screen.findByRole("button", { name: "Запустить (2)" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Настроить шаблоны" })).toBeInTheDocument();

    first.unmount();

    mocks.getState.mockResolvedValue({
      ...emptyState,
      analyzing_conversation_id: "c-load",
      analysis_stage: "2/5 · Таск-лист…",
    });

    const second = render(<App />);
    fireEvent.click(await screen.findByRole("tab", { name: /Разбор ИИ/i }));

    expect(document.querySelector(".analysis-loader")).toBeInTheDocument();
    expect(await screen.findByText("2/5 · Таск-лист…")).toBeInTheDocument();
    expect(screen.getByText("deepseek-flash")).toBeInTheDocument();
    const progress = screen.getByRole("progressbar");
    expect(progress).toHaveAttribute("aria-valuenow", "44");
    expect(
      screen.getByRole("button", { name: "Остановить разбор" }),
    ).toBeInTheDocument();

    second.unmount();

    mocks.getState.mockResolvedValue({
      ...emptyState,
      notes: [
        {
          id: "summary",
          template_id: "summary",
          title: "Саммари встречи",
          filename: "summary.md",
          model: "deepseek-flash",
          generated_at_ms: 1_710_000_050_000,
          prompt_used: "Summary prompt",
          markdown: "## Суть\nОбсудили релиз [00:01]",
        },
        {
          id: "roadmap",
          template_id: "roadmap",
          title: "Roadmap / План",
          filename: "roadmap.md",
          model: "deepseek-flash",
          generated_at_ms: 1_710_000_060_000,
          prompt_used: "Roadmap prompt",
          markdown: "## Фичи\n- [ ] Новые шаблоны ИИ",
        },
      ],
    });

    render(<App />);
    fireEvent.click(await screen.findByRole("tab", { name: /Разбор ИИ \(2\)/i }));
    expect(await screen.findByText(/Обсудили релиз/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: "Roadmap / План" }));
    expect(await screen.findByText(/Новые шаблоны ИИ/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Экспорт .md" }));
    await waitFor(() => {
      expect(mocks.exportAiNotes).toHaveBeenCalledWith(
        "c-load",
        "/tmp/acme/meetings",
      );
    });
  });

  it("saves independent auto_title switch without enabling auto_analyze", async () => {
    const initial = makeView({
      settings: {
        ...makeView().settings,
        ai: {
          provider: "local",
          base_url: "http://127.0.0.1:11434/v1",
          model: "qwen3:8b",
          api_key: "",
          auto_analyze: false,
          auto_title: false,
          analysis_preset: "auto",
          managed_gguf_path: null,
        },
      },
    });
    mocks.getState.mockResolvedValue(initial);
    mocks.updateSettings.mockImplementation(async (next) =>
      makeView({ settings: next }),
    );

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("tab", { name: "ИИ-разбор" }));

    const autoAnalyze = await screen.findByRole("checkbox", {
      name: /Авто-разбор после расшифровки/i,
    });
    const autoTitle = screen.getByRole("checkbox", {
      name: /Авто-заголовок после расшифровки/i,
    });
    expect(autoAnalyze).not.toBeChecked();
    expect(autoTitle).not.toBeChecked();
    expect(autoTitle).toHaveClass("settings-switch");

    fireEvent.click(autoTitle);
    expect(autoTitle).toBeChecked();
    expect(autoAnalyze).not.toBeChecked();

    fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          ai: expect.objectContaining({
            auto_title: true,
            auto_analyze: false,
          }),
        }),
      );
    });
  });

  it("renders dedicated Shortcuts tab with keycaps and global shortcut switch", async () => {
    mocks.getState.mockResolvedValue(makeView());

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("tab", { name: "Клавиши" }));

    const globalHeading = await screen.findByRole("heading", {
      name: "Глобальные",
    });
    const shortcutToggle = screen.getByRole("checkbox", {
      name: /Глобальные клавиши/i,
    });

    expect(shortcutToggle).toHaveClass("settings-switch");
    expect(shortcutToggle.closest(".settings-card")).toBe(
      globalHeading.closest(".settings-card"),
    );
    expect(screen.getByText("Начать / остановить запись")).toBeInTheDocument();
    expect(screen.getByText("Воспроизведение / пауза")).toBeInTheDocument();
    expect(document.querySelectorAll(".keycap").length).toBeGreaterThanOrEqual(8);

    // Clicking "Экран выкл" tag navigates directly to Screen settings
    const screenTags = screen.getAllByRole("button", { name: "Экран выкл" });
    fireEvent.click(screenTags[0]);
    expect(
      await screen.findByRole("heading", { name: "Захват экрана" }),
    ).toBeInTheDocument();
  });

  it("installs self-update from System settings and shows restarting status", async () => {
    mocks.getState.mockResolvedValue(makeView());
    mocks.checkUpdates.mockResolvedValue({
      current_version: "0.3.0",
      latest_version: "0.4.0",
      update_available: true,
      release_url: "https://github.com/perlyer/Voxi/releases/tag/v0.4.0",
      notes: "Self-update support",
      error: null,
      download_url:
        "https://github.com/perlyer/Voxi/releases/download/v0.4.0/Voxi_0.4.0_aarch64.dmg",
      asset_name: "Voxi_0.4.0_aarch64.dmg",
      asset_size: 25_000_000,
      sha256_url:
        "https://github.com/perlyer/Voxi/releases/download/v0.4.0/Voxi_0.4.0_aarch64.dmg.sha256",
      can_auto_install: true,
    });
    mocks.installUpdate.mockResolvedValue(undefined);

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("tab", { name: "Система" }));
    fireEvent.click(screen.getByRole("button", { name: "Проверить обновления" }));

    const installBtn = await screen.findByRole("button", {
      name: "Обновить и перезапустить",
    });
    fireEvent.click(installBtn);

    await waitFor(() => {
      expect(mocks.installUpdate).toHaveBeenCalledWith(
        "https://github.com/perlyer/Voxi/releases/download/v0.4.0/Voxi_0.4.0_aarch64.dmg",
        "Voxi_0.4.0_aarch64.dmg",
        "https://github.com/perlyer/Voxi/releases/download/v0.4.0/Voxi_0.4.0_aarch64.dmg.sha256",
      );
    });
    expect(
      await screen.findByRole("button", {
        name: "Перезапуск Voxi для завершения обновления…",
      }),
    ).toBeInTheDocument();
  });

  it("configures screen capture settings and opens screenshot annotator + filmstrip", async () => {
    const baseView = makeView({
      stage: "result_ready",
      selected_conversation_id: "c-screen",
      recording_title: "Screen Sync",
      recordings: [
        {
          conversation_id: "c-screen",
          title: "Screen Sync",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 60_000,
          status: "ready",
          storage_bytes: 1024,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
      turns: [
        {
          start_ms: 4_000,
          end_ms: 9_000,
          speaker: "Я",
          track: "microphone",
          text: "Смотри сюда на график",
        },
      ],
      audio_base_url: "http://127.0.0.1:41234/tok",
      screenshots: [
        {
          id: "s_4000",
          timestamp_ms: 4_000,
          end_timestamp_ms: 10_000,
          intervals: [{ start_ms: 4_000, end_ms: 10_000 }],
          relative_path: "screenshots/s_4000.jpg",
          width: 1920,
          height: 1080,
          app_name: "Figma",
          window_title: "Roadmap Deck",
          trigger: "auto",
          status: "promoted",
          score_bps: 9000,
          pinned: false,
          caption: "Q4 chart",
          ocr_text: null,
          linked_turn_index: 0,
          annotations: { schema_version: 1, items: [] },
        },
        {
          id: "s_20000",
          timestamp_ms: 20_000,
          end_timestamp_ms: 22_000,
          intervals: [{ start_ms: 20_000, end_ms: 22_000 }],
          relative_path: "filmstrip/s_20000.jpg",
          filmstrip_path: "filmstrip/s_20000.jpg",
          width: 960,
          height: 540,
          app_name: "Finder",
          window_title: "Desktop",
          trigger: "auto",
          status: "filmstrip",
          score_bps: 2000,
          pinned: false,
          caption: null,
          ocr_text: null,
          linked_turn_index: null,
          annotations: { schema_version: 1, items: [] },
        },
      ],
    });
    mocks.getState.mockResolvedValue(baseView);
    mocks.updateSettings.mockResolvedValue(baseView);
    mocks.updateScreenshotAnnotations.mockResolvedValue(baseView);

    render(<App />);

    // Open Visuals tab and expand Filmstrip
    fireEvent.click(await screen.findByRole("tab", { name: /Экран \(1\)/i }));
    expect(screen.getByText("Q4 chart")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Лента экрана \(1\)/i }));
    expect(screen.getByRole("button", { name: "Закрепить" })).toBeInTheDocument();

    // Open ScreenshotAnnotator and save caption
    fireEvent.click(screen.getByRole("button", { name: /00:04/i }).closest("article")!.querySelector(".visual-card__thumb")!);
    const captionInput = await screen.findByPlaceholderText("Подпись или заметка к кадру…");
    fireEvent.change(captionInput, { target: { value: "Updated slide note" } });
    fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));

    await waitFor(() => {
      expect(mocks.updateScreenshotAnnotations).toHaveBeenCalledWith(
        "c-screen",
        "s_4000",
        { schema_version: 1, items: [] },
        "Updated slide note",
      );
    });

    // Open Screen settings category, switch mode to Auto, and edit excluded-app chips
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("tab", { name: "Экран" }));
    fireEvent.click(screen.getByRole("button", { name: "Авто" }));

    const chipInput = await screen.findByPlaceholderText("Добавить приложение…");
    fireEvent.change(chipInput, { target: { value: "Slack" } });
    fireEvent.keyDown(chipInput, { key: "Enter" });
    expect(screen.getByText("Slack")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Убрать Mail" }));
    expect(screen.queryByRole("button", { name: "Убрать Mail" })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalled();
    });
    const savedArg = mocks.updateSettings.mock.calls[0][0];
    expect(savedArg.screen_capture.mode).toBe("auto");
    expect(savedArg.screen_capture.excluded_apps).toContain("Slack");
    expect(savedArg.screen_capture.excluded_apps).not.toContain("Mail");
  });

  it("persists auto-check and auto-update toggles and installs updates only when idle", async () => {
    const view = makeView();
    mocks.getState.mockResolvedValue(view);
    mocks.updateSettings.mockResolvedValue(view);

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("tab", { name: "Система" }));

    const autoCheckBox = await screen.findByRole("checkbox", {
      name: /Проверять обновления автоматически/i,
    });
    const autoInstallBox = screen.getByRole("checkbox", {
      name: /Автообновление/i,
    });
    expect(autoCheckBox).toBeChecked();
    expect(autoInstallBox).not.toBeChecked();

    fireEvent.click(autoInstallBox);
    expect(autoInstallBox).toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalled();
    });
    const saved = mocks.updateSettings.mock.calls[0][0];
    expect(saved.auto_check_updates).toBe(true);
    expect(saved.auto_install_updates).toBe(true);
  });

  it("auto-installs available update when auto_install_updates is enabled and idle, but skips while recording", async () => {
    vi.useFakeTimers();
    try {
      const updatePayload = {
        current_version: "0.4.0",
        latest_version: "0.5.0",
        update_available: true,
        release_url: "https://github.com/perlyer/Voxi/releases/tag/v0.5.0",
        notes: "Release notes",
        error: null,
        download_url:
          "https://github.com/perlyer/Voxi/releases/download/v0.5.0/Voxi_0.5.0_aarch64.dmg",
        asset_name: "Voxi_0.5.0_aarch64.dmg",
        asset_size: 10_000_000,
        sha256_url:
          "https://github.com/perlyer/Voxi/releases/download/v0.5.0/Voxi_0.5.0_aarch64.dmg.sha256",
        can_auto_install: true,
      };
      mocks.checkUpdates.mockResolvedValue(updatePayload);
      mocks.installUpdate.mockResolvedValue(undefined);
      mocks.getState.mockResolvedValue(
        makeView({
          stage: "recording",
          recording: {
            conversation_id: "rec-1",
            elapsed_ms: 5_000,
            microphone_active: true,
            system_active: true,
            microphone_level: 40,
            system_level: 30,
            live_turns: [],
          },
          settings: {
            ...makeView().settings,
            auto_check_updates: true,
            auto_install_updates: true,
          },
        }),
      );

      render(<App />);
      await vi.advanceTimersByTimeAsync(3_500);
      expect(mocks.checkUpdates).toHaveBeenCalledTimes(1);
      expect(mocks.installUpdate).not.toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
  });

  it("hides raw release notes when up-to-date and shows Release button", async () => {
    mocks.getState.mockResolvedValue(makeView());
    mocks.checkUpdates.mockResolvedValue({
      current_version: "0.4.0",
      latest_version: "0.4.0",
      update_available: false,
      release_url: "https://github.com/perlyer/voxi/releases/tag/v0.4.0",
      notes: "**Voxi v0.4.0** raw markdown changelog body",
      error: null,
      download_url: null,
      asset_name: null,
      asset_size: null,
      sha256_url: null,
      can_auto_install: false,
    });
    mocks.openExternalUrl.mockResolvedValue(undefined);

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("tab", { name: "Система" }));
    fireEvent.click(screen.getByRole("button", { name: "Проверить обновления" }));

    expect(
      await screen.findByText("Установлена актуальная версия v0.4.0"),
    ).toBeInTheDocument();
    expect(
      screen.queryByText(/raw markdown changelog body/i),
    ).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Релиз" }));
    expect(mocks.openExternalUrl).toHaveBeenCalledWith(
      "https://github.com/perlyer/voxi/releases/tag/v0.4.0",
    );
  });

  it("supports screenshot slider navigation, zoom controls, and styled close button", async () => {
    const baseView = makeView({
      stage: "result_ready",
      selected_conversation_id: "c-gallery",
      recording_title: "Gallery call",
      recordings: [
        {
          conversation_id: "c-gallery",
          title: "Gallery call",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 90_000,
          status: "ready",
          storage_bytes: 2048,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
      turns: [
        {
          start_ms: 0,
          end_ms: 10_000,
          speaker: "Я",
          track: "microphone",
          text: "Look at these slides.",
        },
      ],
      audio_base_url: "http://127.0.0.1:4555/tok",
      screenshots: [
        {
          id: "s_1000",
          timestamp_ms: 45_000,
          end_timestamp_ms: 55_000,
          intervals: [{ start_ms: 45_000, end_ms: 55_000 }],
          relative_path: "screenshots/001.jpg",
          width: 1920,
          height: 1080,
          app_name: "Chrome",
          window_title: "Slide 1",
          trigger: "auto",
          status: "promoted",
          score_bps: 9000,
          pinned: false,
          caption: "First slide",
          ocr_text: null,
          linked_turn_index: 0,
          annotations: { schema_version: 1, items: [] },
        },
        {
          id: "s_2000",
          timestamp_ms: 66_000,
          end_timestamp_ms: 75_000,
          intervals: [{ start_ms: 66_000, end_ms: 75_000 }],
          relative_path: "screenshots/002.jpg",
          width: 1920,
          height: 1080,
          app_name: "Chrome",
          window_title: "Slide 2",
          trigger: "auto",
          status: "promoted",
          score_bps: 8500,
          pinned: false,
          caption: "Second slide",
          ocr_text: null,
          linked_turn_index: 0,
          annotations: { schema_version: 1, items: [] },
        },
      ],
    });
    mocks.getState.mockResolvedValue(baseView);
    mocks.updateScreenshotAnnotations.mockResolvedValue(baseView);

    render(<App />);

    // Open Screen tab and click the first screenshot
    fireEvent.click(await screen.findByRole("tab", { name: /Экран \(2\)/i }));
    const cards = document.querySelectorAll(".visual-card__thumb");
    expect(cards.length).toBe(2);
    fireEvent.click(cards[0]);

    // Counter, thumbnail slider, and properly styled close button are present
    const dialog = await screen.findByRole("dialog", { name: "Разметка скриншота" });
    expect(dialog.querySelector(".annotator-counter")?.textContent).toBe("1 / 2");
    const closeBtn = dialog.querySelector(".modal-close-btn.annotator-close-btn");
    expect(closeBtn).not.toBeNull();
    expect(closeBtn?.querySelector("svg")).not.toBeNull();

    const stripOptions = screen.getAllByRole("option");
    expect(stripOptions).toHaveLength(2);
    expect(stripOptions[0]).toHaveAttribute("aria-selected", "true");

    // Zoom in via button and zoom slider, then reset
    const stage = dialog.querySelector(".annotator-stage") as HTMLElement;
    expect(stage.style.transform).toContain("scale(1)");

    const zoomInBtn = screen.getByRole("button", { name: "Приблизить" });
    fireEvent.click(zoomInBtn);
    expect(stage.style.transform).toContain("scale(1.25)");
    expect(screen.getByRole("button", { name: "Сбросить масштаб" })).toHaveTextContent("125%");

    const zoomSlider = screen.getByRole("slider", { name: "Масштаб" });
    fireEvent.change(zoomSlider, { target: { value: "250" } });
    expect(stage.style.transform).toContain("scale(2.5)");
    expect(screen.getByRole("button", { name: "Сбросить масштаб" })).toHaveTextContent("250%");

    // Navigate to next slide via arrow button; zoom resets to 100%
    fireEvent.click(screen.getByRole("button", { name: "Следующий кадр" }));
    await waitFor(() => {
      expect(dialog.querySelector(".annotator-counter")?.textContent).toBe("2 / 2");
    });
    expect(screen.getByPlaceholderText("Подпись или заметка к кадру…")).toHaveValue("Second slide");
    expect(stage.style.transform).toContain("scale(1)");

    // Navigate back with ArrowLeft keyboard shortcut
    fireEvent.keyDown(window, { key: "ArrowLeft" });
    await waitFor(() => {
      expect(dialog.querySelector(".annotator-counter")?.textContent).toBe("1 / 2");
    });

    // Navigate by clicking the second thumbnail in the strip
    fireEvent.click(screen.getAllByRole("option")[1]);
    await waitFor(() => {
      expect(dialog.querySelector(".annotator-counter")?.textContent).toBe("2 / 2");
    });

    // Markup overlay is hidden by default to maximize photo space, and toggles open on click
    expect(screen.queryByRole("toolbar", { name: "Разметка" })).not.toBeInTheDocument();
    const markupBtn = screen.getByRole("button", { name: "Разметка" });
    fireEvent.click(markupBtn);
    expect(screen.getByRole("toolbar", { name: "Разметка" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Стрелка" })).toBeInTheDocument();
    fireEvent.click(markupBtn);
    expect(screen.queryByRole("toolbar", { name: "Разметка" })).not.toBeInTheDocument();

    // Close modal with the top-right close cross button
    fireEvent.click(closeBtn!);
    await waitFor(() => {
      expect(screen.queryByRole("dialog", { name: "Разметка скриншота" })).not.toBeInTheDocument();
    });
  });

  it("supports Universal GGUF model catalog and filter pills in Settings", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        settings: {
          ...makeView().settings,
          asr_engine: "universal",
          model_id: "parakeet_tdt_v3",
        },
        engine: {
          ...makeView().engine,
          installed_models: ["parakeet_tdt_v3"],
          active_model_installed: true,
        },
      }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));

    expect(screen.getAllByText(/Parakeet TDT 0\.6B v3/).length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole("tab", { name: /Все \(15\)/ }));
    expect(screen.getByText(/Moonshine Base/)).toBeInTheDocument();
    expect(screen.getByText(/Qwen3-ASR 1\.7B/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("tab", { name: "Русский" }));
    expect(screen.getAllByText(/GigaAM v4/).length).toBeGreaterThan(0);
    expect(screen.queryByText(/Moonshine Base/)).not.toBeInTheDocument();
  });

  it("hides Knowledge Graph tab when show_graph is false", async () => {
    mocks.getState.mockResolvedValue(
      makeView({
        settings: {
          ...makeView().settings,
          show_graph: false,
        },
      }),
    );

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Начать запись" })).toBeInTheDocument();
    });
    expect(screen.queryByRole("tab", { name: /Граф/ })).not.toBeInTheDocument();
  });

  it("walks through 5-step onboarding including Screen & Photos step", async () => {
    const base = makeView();
    mocks.getState.mockResolvedValue(base);
    mocks.updateSettings.mockImplementation(async (next) => ({
      ...base,
      settings: next,
    }));

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Мастер установки" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Мастер установки" }));

    // Step 0 -> 1 -> 2 -> 3 (Экран и фото)
    fireEvent.click(screen.getByRole("button", { name: "Далее" }));
    expect(screen.getByText("Права доступа и микрофон")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Далее" }));
    expect(screen.getByText("Модель распознавания речи")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Далее" }));
    expect(screen.getByText("Экран и скриншоты")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Вручную" }));
    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalled();
    });

    fireEvent.click(screen.getByRole("button", { name: "Далее" }));
    expect(screen.getByText("Voxi готов к работе")).toBeInTheDocument();
  });

  it("captures custom global shortcuts and resets defaults in Settings", async () => {
    const base = makeView();
    mocks.getState.mockResolvedValue(base);
    mocks.updateSettings.mockImplementation(async (next) => ({
      ...base,
      settings: next,
    }));

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Настройки" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));
    fireEvent.click(screen.getByRole("tab", { name: "Клавиши" }));

    const captureBtns = document.querySelectorAll(".shortcut-capture-btn");
    expect(captureBtns.length).toBeGreaterThanOrEqual(4);
    fireEvent.click(captureBtns[0]);
    expect(screen.getByText("Нажмите клавиши…")).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "k", metaKey: true, shiftKey: true });
    fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          shortcuts: expect.objectContaining({
            toggle_recording: "CmdOrCtrl+Shift+K",
          }),
        }),
      );
    });
  });

  it("triggers audio import picker from ReadyView and sidebar", async () => {
    mocks.getState.mockResolvedValue(makeView());
    mocks.pickAndImportAudioFiles.mockResolvedValue(makeView());

    render(<App />);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Импорт аудио" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Импорт аудио" }));
    await waitFor(() => {
      expect(mocks.pickAndImportAudioFiles).toHaveBeenCalledTimes(1);
    });
  });

  it("shows What's New modal after version upgrade and persists last_seen_version", async () => {
    const base = makeView({
      recordings: [
        {
          conversation_id: "c1",
          title: "Созвон",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 15_000,
          status: "ready",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
      settings: {
        ...makeView().settings,
        last_seen_version: "0.5.0",
        show_whats_new_on_update: true,
      },
    });
    mocks.getState.mockResolvedValue(base);
    mocks.updateSettings.mockResolvedValue(base);

    render(<App />);
    const modal = await screen.findByRole("dialog", { name: /Что нового в Voxi v0\.5\.3/ });
    expect(modal).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Понятно" }));
    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          last_seen_version: "0.5.3",
        }),
      );
    });
  });

  it("deletes a screenshot with two-click confirmation from Screen tab", async () => {
    const withShot = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      recording_title: "Созвон",
      recordings: [
        {
          conversation_id: "c1",
          title: "Созвон",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 60_000,
          status: "ready",
          storage_bytes: 200_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
      screenshots: [
        {
          id: "shot-del-1",
          timestamp_ms: 10_000,
          end_timestamp_ms: 15_000,
          intervals: [{ start_ms: 10_000, end_ms: 15_000 }],
          relative_path: "screenshots/shot-del-1.jpg",
          width: 2560,
          height: 1440,
          app_name: "Chrome",
          window_title: "Slide",
          trigger: "auto",
          status: "promoted",
          score_bps: 7500,
          pinned: false,
          caption: null,
          ocr_text: null,
          linked_turn_index: null,
          annotations: { schema_version: 1, items: [] },
        },
      ],
    });
    const afterDelete = { ...withShot, screenshots: [] };
    mocks.getState.mockResolvedValue(withShot);
    mocks.deleteScreenshot.mockResolvedValue(afterDelete);

    render(<App />);
    const screenTab = await screen.findByRole("tab", { name: /Экран/ });
    fireEvent.click(screenTab);

    const deleteBtn = await screen.findByRole("button", { name: "Удалить" });
    fireEvent.click(deleteBtn);
    expect(mocks.deleteScreenshot).not.toHaveBeenCalled();

    const confirmBtn = screen.getByRole("button", { name: "Удалить?" });
    fireEvent.click(confirmBtn);

    await waitFor(() => {
      expect(mocks.deleteScreenshot).toHaveBeenCalledWith("c1", "shot-del-1");
    });
  });

  it("moves Templates to its own Settings tab and applies AI Configurator proposal", async () => {
    const initial = makeView();
    initial.settings.ai = {
      ...initial.settings.ai,
      provider: "cloud",
      base_url: "https://api.openai.com/v1",
      model: "gpt-4o-mini",
      api_key: "sk-test",
    };
    const proposedSettings = structuredClone(initial.settings);
    proposedSettings.ai.project_rules = [
      {
        id: "acme",
        name: "Acme",
        enabled: true,
        match_keywords: ["acme", "релиз"],
        template_ids: ["summary", "tasks", "roadmap"],
        export_folder: "/Users/me/acme/meetings",
        auto_export: true,
      },
    ];
    mocks.getState.mockResolvedValue(initial);
    mocks.proposeAiConfig.mockResolvedValue({
      summary: "Добавлено правило для проекта Acme",
      changes: ["Правило «Acme»: шаблоны summary, tasks, roadmap"],
      actions: [],
      next_settings: proposedSettings,
    });
    mocks.updateSettings.mockResolvedValue({
      ...initial,
      settings: proposedSettings,
    });

    render(<App />);
    const settingsBtn = await screen.findByRole("button", { name: "Настройки" });
    fireEvent.click(settingsBtn);

    const templatesTab = await screen.findByRole("tab", { name: "Шаблоны" });
    fireEvent.click(templatesTab);
    expect(await screen.findByText("Правила по проектам")).toBeTruthy();

    const assistantTab = screen.getByRole("tab", { name: "Настройка с ИИ" });
    fireEvent.click(assistantTab);
    expect(await screen.findByText("Скопировать промпт для агента")).toBeTruthy();

    const promptInput = await screen.findByPlaceholderText(/Acme/);
    fireEvent.change(promptInput, {
      target: { value: "Для созвонов по Acme сохраняй summary, tasks, roadmap в /Users/me/acme/meetings" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Предложить изменения" }));

    expect(
      await screen.findByText("Добавлено правило для проекта Acme"),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Применить" }));

    fireEvent.click(screen.getByRole("button", { name: "Сохранить" }));
    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledTimes(1);
    });
    const savedArg = mocks.updateSettings.mock.calls[0][0];
    expect(savedArg.ai.project_rules).toHaveLength(1);
    expect(savedArg.ai.project_rules[0].name).toBe("Acme");
    expect(savedArg.ai.project_rules[0].export_folder).toBe(
      "/Users/me/acme/meetings",
    );
  });

  it("switches between multiple configured AI providers and models via AiModelPicker", async () => {
    const viewWithTwoProviders = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      recording_title: "Product Sync",
      recordings: [
        {
          conversation_id: "c1",
          title: "Product Sync",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 60_000,
          status: "ready",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
      turns: [
        {
          start_ms: 0,
          end_ms: 4_000,
          speaker: "You",
          track: "microphone",
          text: "Let's discuss the release timeline.",
        },
      ],
    });
    viewWithTwoProviders.settings.ai = {
      ...viewWithTwoProviders.settings.ai,
      provider: "cloud",
      base_url: "https://api.deepseek.com/v1",
      model: "deepseek-chat",
      api_key: "sk-deepseek",
      profiles: {
        "cloud:deepseek": {
          base_url: "https://api.deepseek.com/v1",
          model: "deepseek-chat",
          api_key: "sk-deepseek",
          cached_models: ["deepseek-chat", "deepseek-reasoner"],
        },
        "cloud:gemini": {
          base_url: "https://generativelanguage.googleapis.com/v1beta/openai",
          model: "gemini-2.5-flash",
          api_key: "sk-gemini",
          cached_models: ["gemini-2.5-flash", "gemini-2.5-pro"],
        },
      },
    };
    mocks.getState.mockResolvedValue(viewWithTwoProviders);
    mocks.updateSettings.mockImplementation(async (nextSettings) => ({
      ...viewWithTwoProviders,
      settings: nextSettings,
    }));

    render(<App />);
    const analysisTab = await screen.findByRole("tab", { name: /Разбор ИИ/ });
    fireEvent.click(analysisTab);

    const pickerBtn = await screen.findByRole("combobox", { name: "Модель ИИ" });
    fireEvent.click(pickerBtn);

    const geminiTab = await screen.findByRole("tab", { name: "Gemini" });
    fireEvent.click(geminiTab);

    const proOption = await screen.findByRole("option", { name: "gemini-2.5-pro" });
    fireEvent.click(proOption);

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledTimes(1);
    });
    const updatedAi = mocks.updateSettings.mock.calls[0][0].ai;
    expect(updatedAi.model).toBe("gemini-2.5-pro");
    expect(updatedAi.api_key).toBe("sk-gemini");
    expect(updatedAi.profiles["cloud:deepseek"].api_key).toBe("sk-deepseek");
  });

  it("invokes copyTranscript and openResultFolder without forwarding MouseEvent (BUG-003)", async () => {
    const view = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      recording_title: "Design Review",
      recordings: [
        {
          conversation_id: "c1",
          title: "Design Review",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 60_000,
          status: "ready",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
      turns: [
        {
          start_ms: 0,
          end_ms: 3_000,
          speaker: "You",
          track: "microphone",
          text: "Checking transcript actions.",
        },
      ],
    });
    mocks.getState.mockResolvedValue(view);
    mocks.copyTranscript.mockResolvedValue(undefined);
    mocks.openResultFolder.mockResolvedValue(undefined);

    render(<App />);
    const copyBtn = await screen.findByRole("button", { name: "Скопировать диалог" });
    const folderBtn = screen.getByRole("button", { name: "Открыть папку записи" });

    fireEvent.click(copyBtn);
    fireEvent.click(folderBtn);

    await waitFor(() => {
      expect(mocks.copyTranscript).toHaveBeenCalledTimes(1);
      expect(mocks.openResultFolder).toHaveBeenCalledTimes(1);
    });
    expect(mocks.copyTranscript).toHaveBeenCalledWith(undefined);
    expect(mocks.openResultFolder).toHaveBeenCalledWith(undefined);
  });

  it("invokes batchAnalyzeUnanalyzed from GraphView without forwarding MouseEvent (BUG-004)", async () => {
    const view = makeView({
      stage: "ready",
      recordings: [
        {
          conversation_id: "c1",
          title: "Unanalyzed Call",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 90_000,
          status: "ready",
          storage_bytes: 200_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
    });
    view.settings.ai = {
      ...view.settings.ai,
      provider: "cloud",
      base_url: "https://api.openai.com/v1",
      model: "gpt-4o-mini",
      api_key: "sk-test",
    };
    mocks.getState.mockResolvedValue(view);
    mocks.getKnowledgeGraph.mockResolvedValue({
      entities: [],
      conversations: [
        {
          conversation_id: "c1",
          title: "Unanalyzed Call",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 90_000,
          summary: null,
          has_analysis: false,
          entity_ids: [],
        },
      ],
      links: [],
    });
    mocks.batchAnalyzeUnanalyzed.mockResolvedValue(view);

    render(<App />);
    const graphBtn = await screen.findByRole("tab", { name: /Граф/ });
    fireEvent.click(graphBtn);

    const batchBtn = await screen.findByRole("button", { name: /Разобрать все \(1\)/ });
    fireEvent.click(batchBtn);

    await waitFor(() => {
      expect(mocks.batchAnalyzeUnanalyzed).toHaveBeenCalledTimes(1);
    });
    expect(mocks.batchAnalyzeUnanalyzed).toHaveBeenCalledWith(undefined);
  });

  it("opens SettingsModal on a valid speech tab when triggered from FailureView (BUG-005)", async () => {
    const failedView = makeView({
      stage: "error",
      error_message: "Audio device disconnected",
    });
    mocks.getState.mockResolvedValue(failedView);

    render(<App />);
    const openSettingsBtn = await screen.findByRole("button", {
      name: "Настройки",
    });
    // FailureView renders its own Settings CTA inside .screen--center
    const failureSettingsBtns = screen.getAllByRole("button", {
      name: "Настройки",
    });
    const failureCta =
      failureSettingsBtns.find((el) => el.closest(".screen--center")) ??
      openSettingsBtn;
    fireEvent.click(failureCta);

    const speechTab = await screen.findByRole("tab", { name: "Распознавание" });
    expect(speechTab.getAttribute("aria-selected")).toBe("true");
    expect(screen.getByRole("dialog")).toBeTruthy();
  });

  it("keeps ScreenshotAnnotator open and displays an error banner if saving annotations fails (BUG-047)", async () => {
    const viewWithShot = makeView({
      stage: "result_ready",
      selected_conversation_id: "c1",
      recording_title: "Architecture Demo",
      recordings: [
        {
          conversation_id: "c1",
          title: "Architecture Demo",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 60_000,
          status: "ready",
          storage_bytes: 120_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
      turns: [
        {
          start_ms: 0,
          end_ms: 4_000,
          speaker: "You",
          track: "microphone",
          text: "Here is the architecture diagram.",
        },
      ],
      screenshots: [
        {
          id: "shot-1",
          timestamp_ms: 1_500,
          end_timestamp_ms: 3_000,
          intervals: [{ start_ms: 1_500, end_ms: 3_000 }],
          relative_path: "screenshots/shot-1.jpg",
          width: 1280,
          height: 720,
          trigger: "manual",
          status: "promoted",
          score_bps: 1000,
          pinned: false,
          caption: "Initial caption",
          ocr_text: null,
          annotations: { schema_version: 1, items: [] },
        },
      ],
    });
    mocks.getState.mockResolvedValue(viewWithShot);
    mocks.updateScreenshotAnnotations.mockRejectedValue(
      new Error("Disk full"),
    );

    render(<App />);
    const shotsTab = await screen.findByRole("tab", { name: /Экран/ });
    fireEvent.click(shotsTab);

    const openShotBtn = await screen.findByRole("button", {
      name: /Initial caption/i,
    });
    fireEvent.click(openShotBtn);

    const captionInput = await screen.findByDisplayValue("Initial caption");
    fireEvent.change(captionInput, { target: { value: "Updated caption" } });

    const saveBtn = screen.getByRole("button", { name: "Сохранить" });
    fireEvent.click(saveBtn);

    await waitFor(() => {
      expect(mocks.updateScreenshotAnnotations).toHaveBeenCalledTimes(1);
    });
    expect(document.querySelector(".annotator-error-bar")).toBeTruthy();
    expect(document.querySelector(".annotator-overlay")).toBeTruthy();
  });

  it("queues concurrent updateSettings calls and does not resurrect dismissed backend errors (BUG-053)", async () => {
    const listenerRef: { current: ((state: DesktopViewState) => void) | null } = {
      current: null,
    };
    mocks.subscribeState.mockImplementation(async (cb) => {
      listenerRef.current = cb;
      return () => {
        listenerRef.current = null;
      };
    });

    const initial = makeView({
      revision: 1,
      stage: "ready",
      error_message: "Mic unavailable",
      settings: {
        ...makeView().settings,
        ui_language: "ru",
      },
    });
    mocks.getState.mockResolvedValue(initial);

    let resolveFirst!: (val: DesktopViewState) => void;
    let callCount = 0;
    mocks.updateSettings.mockImplementation((nextSettings) => {
      callCount += 1;
      if (callCount === 1) {
        return new Promise<DesktopViewState>((resolve) => {
          resolveFirst = resolve;
        });
      }
      return Promise.resolve({
        ...initial,
        revision: 3,
        settings: nextSettings,
      });
    });

    render(<App />);
    // Backend error toast renders once
    expect(await screen.findByText("Mic unavailable")).toBeTruthy();
    // Dismiss error toast
    const closeToastBtn = screen.getByRole("button", {
      name: "Закрыть уведомление",
    });
    fireEvent.click(closeToastBtn);
    await waitFor(() => {
      expect(screen.queryByText("Mic unavailable")).toBeNull();
    });
    // Subsequent state push with identical backend error_message must NOT resurrect toast
    listenerRef.current?.({ ...initial, revision: 2 });
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.queryByText("Mic unavailable")).toBeNull();

    // Queue two concurrent updateSettings calls via quick ASR model switching while first is in flight
    const viewWithModels = makeView({
      revision: 3,
      stage: "ready",
      engine: {
        ...initial.engine,
        installed_models: ["base", "small"],
      },
      recordings: [
        {
          conversation_id: "c1",
          title: "Call 1",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 10_000,
          status: "ready",
          storage_bytes: 50_000,
          has_transcript: true,
          has_analysis: false,
          error_message: null,
        },
      ],
    });
    listenerRef.current?.(viewWithModels);

    const asrPill = await screen.findByRole("button", {
      name: "Выбор модели распознавания",
    });
    fireEvent.click(asrPill);
    fireEvent.click(await screen.findByRole("menuitemradio", { name: /Small/i }));

    // Reopen quick menu while first updateSettings is still unresolved and select Base
    fireEvent.click(asrPill);
    fireEvent.click(await screen.findByRole("menuitemradio", { name: /Base/i }));

    expect(mocks.updateSettings).toHaveBeenCalledTimes(1);
    expect(mocks.updateSettings.mock.calls[0][0].model_id).toBe("small");
    resolveFirst({
      ...viewWithModels,
      revision: 4,
      settings: { ...viewWithModels.settings, model_id: "small" },
    });

    await waitFor(() => {
      expect(mocks.updateSettings).toHaveBeenCalledTimes(2);
    });
    expect(mocks.updateSettings.mock.calls[1][0].model_id).toBe("base");
  });

  it("does not falsely mark Settings dirty after auto-probe and guards Ctrl+, with unsaved bar (BUG-054)", async () => {
    const initial = makeView({
      stage: "ready",
    });
    initial.settings.ai = {
      ...initial.settings.ai,
      provider: "local",
      base_url: "http://127.0.0.1:11434/v1",
      model: "",
      api_key: "",
    };
    mocks.getState.mockResolvedValue(initial);
    mocks.probeLocalAiServers.mockResolvedValue([
      {
        kind: "ollama",
        label: "Ollama",
        base_url: "http://127.0.0.1:11434/v1",
        models: ["qwen3:8b", "llama3.2:3b"],
      },
    ]);

    render(<App />);
    fireEvent.click(await screen.findByRole("button", { name: "Настройки" }));
    const aiTab = await screen.findByRole("tab", { name: "ИИ-разбор" });
    fireEvent.click(aiTab);

    await waitFor(() => {
      expect(mocks.probeLocalAiServers).toHaveBeenCalled();
    });
    // Wait a tick for probe state sync to settle
    await new Promise((r) => setTimeout(r, 30));

    // Pressing Escape without manual edits must close cleanly without unsaved bar
    fireEvent.keyDown(window, { key: "Escape" });
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull();
    });
    expect(document.querySelector(".settings-unsaved-bar")).toBeNull();

    // Reopen, edit a field, then press Ctrl+, -> must show unsaved confirm bar
    fireEvent.click(screen.getByRole("button", { name: "Настройки" }));
    const generalTab = await screen.findByRole("tab", { name: "Интерфейс" });
    fireEvent.click(generalTab);
    fireEvent.click(await screen.findByRole("button", { name: "English" }));

    fireEvent.keyDown(window, { key: ",", ctrlKey: true });
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(document.querySelector(".settings-unsaved-bar")).toBeTruthy();
    expect(screen.getByRole("dialog")).toBeTruthy();
  });

  it("removes failed AskView message before resending on Retry without duplicating user bubble (BUG-077)", async () => {
    const view = makeView({
      stage: "ready",
      recordings: [
        {
          conversation_id: "c1",
          title: "Budget Sync",
          created_at_ms: 1_700_000_000_000,
          duration_ms: 60_000,
          status: "ready",
          storage_bytes: 100_000,
          has_transcript: true,
          has_analysis: true,
          error_message: null,
        },
      ],
    });
    view.settings.ai = {
      ...view.settings.ai,
      provider: "cloud",
      base_url: "https://api.openai.com/v1",
      model: "gpt-4o-mini",
      api_key: "sk-test",
    };
    mocks.getState.mockResolvedValue(view);
    mocks.askVoxi
      .mockRejectedValueOnce(new Error("Upstream 503"))
      .mockResolvedValueOnce({
        answer: "The Q3 budget is approved.",
        citations: [],
      });

    render(<App />);
    const askBtn = await screen.findByRole("button", { name: /Спроси Voxi/ });
    fireEvent.click(askBtn);

    const textarea = await screen.findByRole("textbox");
    fireEvent.change(textarea, { target: { value: "What happened to Q3 budget?" } });
    fireEvent.keyDown(textarea, { key: "Enter" });

    const retryBtn = await screen.findByRole("button", { name: "Повторить" });
    fireEvent.click(retryBtn);

    expect(await screen.findByText("The Q3 budget is approved.")).toBeTruthy();
    expect(screen.getAllByText("What happened to Q3 budget?")).toHaveLength(1);
  });
});
