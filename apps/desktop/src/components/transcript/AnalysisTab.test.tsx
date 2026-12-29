import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { createRef, useRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const apiMocks = vi.hoisted(() => ({
  askVoxi: vi.fn(),
  cancelAsk: vi.fn(),
  deleteAskSession: vi.fn(),
  getAskSession: vi.fn(),
  listAskSessions: vi.fn(),
  subscribeAskChunk: vi.fn(),
  exportAiNotes: vi.fn(),
  exportObsidian: vi.fn(),
  pickExportFolder: vi.fn(),
}));

vi.mock("../../api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../api")>();
  return {
    ...actual,
    askVoxi: apiMocks.askVoxi,
    cancelAsk: apiMocks.cancelAsk,
    deleteAskSession: apiMocks.deleteAskSession,
    getAskSession: apiMocks.getAskSession,
    listAskSessions: apiMocks.listAskSessions,
    subscribeAskChunk: apiMocks.subscribeAskChunk,
    exportAiNotes: apiMocks.exportAiNotes,
    exportObsidian: apiMocks.exportObsidian,
    pickExportFolder: apiMocks.pickExportFolder,
  };
});

import {
  useExternalScrollClose,
  usePopoverDismiss,
} from "../../hooks/useFloatingPopover";
import { getStrings } from "../../i18n";
import {
  DEFAULT_AI_SETTINGS,
  type AnalysisNoteV1,
  type DesktopViewState,
  type ScreenshotEntry,
} from "../../model";
import { AskView, type AskChatEntry } from "../AskView";
import { ScreenshotAnnotator } from "../ScreenshotAnnotator";
import {
  appendScreenshotQueryParam,
  screenshotAnnotationRevision,
  screenshotThumbnailUrl,
} from "../annotator/AnnotatorFooter";
import { StorageCleanupDialog } from "../settings/StorageCleanupDialog";
import { AnalysisTab } from "./AnalysisTab";

const en = getStrings("en");

function makeNote(id = "note-1", markdown = "## Summary\n- [ ] Ship fix"): AnalysisNoteV1 {
  return {
    id,
    template_id: "summary",
    title: "Meeting Summary",
    filename: "summary.md",
    markdown,
    model: "gpt-4o-mini",
    generated_at_ms: 1_700_000_000_000,
    prompt_used: "",
  };
}

function makeScreenshot(overrides: Partial<ScreenshotEntry> = {}): ScreenshotEntry {
  return {
    id: "shot-1",
    timestamp_ms: 4_000,
    end_timestamp_ms: 8_000,
    intervals: [{ start_ms: 4_000, end_ms: 8_000 }],
    relative_path: "visuals/s_004000.jpg",
    width: 1280,
    height: 720,
    trigger: "manual",
    pinned: false,
    status: "promoted",
    score_bps: 1000,
    app_name: "Figma",
    window_title: "Architecture",
    caption: "Initial caption",
    ocr_text: null,
    linked_turn_index: 0,
    annotations: { schema_version: 1, items: [] },
    ...overrides,
  };
}

function makeMinimalView(): DesktopViewState {
  return {
    revision: 1,
    stage: "ready",
    selected_conversation_id: null,
    active_result: null,
    recordings: [],
    recording: null,
    processing: null,
    failure: null,
    audio_base_url: "http://127.0.0.1:43210",
    settings: {
      ui_language: "en",
      ai: {
        ...DEFAULT_AI_SETTINGS,
        provider: "cloud",
        api_key: "sk-test",
        model: "gpt-4o-mini",
      },
    },
    engine: {
      backend_name: "Metal",
      installed_models: ["parakeet-tdt-0.6b-v3"],
      download_progress: null,
      sherpa_installed: false,
      diarization_installed_models: [],
      whisper_server_installed: false,
      cuda_available: false,
      vulkan_available: false,
      llama_server_installed: false,
      llama_installed_models: [],
      llama_running_model: null,
      llama_port: null,
      apple_intelligence_available: false,
    },
    preflight: {
      platform: "macos",
      microphone: "granted",
      screen_recording: "granted",
      can_record_microphone: true,
      can_record_system_audio: true,
      whisper_ready: true,
      issues: [],
    },
    analyzing: false,
    analysis_stage: null,
    batch_analysis: null,
    ai_configured: true,
    screenshots: [],
    live_screenshots: [],
    screen_capture_paused: false,
    ai_notes: [],
    user_notes: "",
    platform: "macos",
    app_version: "0.6.0",
  } as unknown as DesktopViewState;
}

describe("Slice 4 P0/P1/P2 UI regressions", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    apiMocks.cancelAsk.mockResolvedValue(undefined);
    apiMocks.listAskSessions.mockResolvedValue([]);
    apiMocks.subscribeAskChunk.mockResolvedValue(() => {});
    apiMocks.askVoxi.mockReturnValue(new Promise(() => {}));
  });

  afterEach(() => {
    cleanup();
  });

  it("VBUG-005: AnalysisTab transitions notes=[] -> notes=[note] -> notes=[] without React hooks crash", () => {
    const baseProps = {
      conversationId: "conv-1",
      recordingTitle: "Standup",
      turns: [{ start_ms: 0, end_ms: 1000, speaker: "You", track: "microphone" as const, text: "Hello" }],
      analysis: null,
      resolvedTemplates: [],
      matchedRule: null,
      effectiveExportFolder: null,
      aiConfigured: true,
      aiSettings: DEFAULT_AI_SETTINGS,
      appleIntelligenceAvailable: false,
      analyzing: false,
      analysisStage: null,
      analysisPreset: "auto" as const,
      activeDocId: "note-1",
      setActiveDocId: vi.fn(),
      pending: null,
      uiLanguage: "en",
      s: en.transcript,
      onOpenSettings: vi.fn(),
      onAnalyze: vi.fn(),
      onCopyAnalysis: vi.fn(),
      onApplySuggestedTitle: vi.fn(),
      onNoteTimestampClick: vi.fn(),
    };

    const { rerender } = render(<AnalysisTab {...baseProps} notes={[]} />);
    rerender(<AnalysisTab {...baseProps} notes={[makeNote()]} />);
    expect(screen.getByText("Summary")).toBeTruthy();

    rerender(<AnalysisTab {...baseProps} notes={[]} />);
    expect(screen.queryByText("Summary")).toBeNull();
  });

  it("VBUG-028: AnalysisTab keeps inline note editor open on save failure and closes only on success", async () => {
    const onUpdateAiNote = vi
      .fn<((id: string, md: string) => Promise<boolean>)>()
      .mockResolvedValueOnce(false)
      .mockRejectedValueOnce(new Error("disk full"))
      .mockResolvedValueOnce(true);
    const onNotify = vi.fn();

    render(
      <AnalysisTab
        conversationId="conv-1"
        recordingTitle="Standup"
        turns={[]}
        analysis={null}
        notes={[makeNote()]}
        resolvedTemplates={[]}
        matchedRule={null}
        effectiveExportFolder={null}
        aiConfigured={true}
        aiSettings={DEFAULT_AI_SETTINGS}
        appleIntelligenceAvailable={false}
        analyzing={false}
        analysisStage={null}
        analysisPreset="auto"
        activeDocId="note-1"
        setActiveDocId={vi.fn()}
        pending={null}
        uiLanguage="en"
        s={en.transcript}
        onOpenSettings={vi.fn()}
        onAnalyze={vi.fn()}
        onUpdateAiNote={onUpdateAiNote}
        onCopyAnalysis={vi.fn()}
        onApplySuggestedTitle={vi.fn()}
        onNoteTimestampClick={vi.fn()}
        onNotify={onNotify}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: en.transcript.templatesEditNote }));
    const editor = screen.getByLabelText(en.transcript.templatesEditNote) as HTMLTextAreaElement;
    fireEvent.change(editor, { target: { value: "Updated critical draft" } });

    // 1) Returns false -> editor stays mounted with draft intact
    fireEvent.click(screen.getByRole("button", { name: en.transcript.templatesSaveNote }));
    await waitFor(() => expect(onUpdateAiNote).toHaveBeenCalledTimes(1));
    expect((screen.getByLabelText(en.transcript.templatesEditNote) as HTMLTextAreaElement).value).toBe(
      "Updated critical draft",
    );

    // 2) Rejects -> editor stays mounted and notifies error
    fireEvent.click(screen.getByRole("button", { name: en.transcript.templatesSaveNote }));
    await waitFor(() => expect(onUpdateAiNote).toHaveBeenCalledTimes(2));
    expect(onNotify).toHaveBeenCalledWith("disk full", true);
    expect((screen.getByLabelText(en.transcript.templatesEditNote) as HTMLTextAreaElement).value).toBe(
      "Updated critical draft",
    );

    // 3) Resolves true -> editor closes cleanly
    fireEvent.click(screen.getByRole("button", { name: en.transcript.templatesSaveNote }));
    await waitFor(() => expect(screen.queryByLabelText(en.transcript.templatesEditNote)).toBeNull());
  });

  it("VBUG-026: preserves existing query params for ?raw=1 and busts thumbnail cache on in-place redaction edits", () => {
    expect(appendScreenshotQueryParam("http://127.0.0.1:99/a.jpg?token=t1", "raw", "1")).toBe(
      "http://127.0.0.1:99/a.jpg?token=t1&raw=1",
    );
    expect(appendScreenshotQueryParam("data:image/png;base64,AAAA", "raw", "1")).toBe(
      "data:image/png;base64,AAAA",
    );

    const shotA = makeScreenshot({
      annotations: {
        schema_version: 1,
        items: [{ kind: "redact", id: "r1", x: 0.1, y: 0.1, w: 0.2, h: 0.2, style: "solid" }],
      },
    });
    const shotB = makeScreenshot({
      annotations: {
        schema_version: 1,
        items: [{ kind: "redact", id: "r1", x: 0.3, y: 0.1, w: 0.2, h: 0.2, style: "solid" }],
      },
    });

    const revA = screenshotAnnotationRevision(shotA);
    const revB = screenshotAnnotationRevision(shotB);
    expect(revA).toBeTruthy();
    expect(revB).toBeTruthy();
    expect(revA).not.toBe(revB);

    const urlA = screenshotThumbnailUrl("http://127.0.0.1:99", "conv-1", shotA);
    const urlB = screenshotThumbnailUrl("http://127.0.0.1:99", "conv-1", shotB);
    expect(urlA).toContain("v=");
    expect(urlA).not.toBe(urlB);
  });

  it("VBUG-004 & VBUG-027: Annotator Text tool prevents pointerdown blur, isolates Esc/Enter, and quickMode Enter does not hijack buttons", async () => {
    const onSave = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();
    const { container } = render(
      <ScreenshotAnnotator
        conversationId="conv-1"
        screenshot={makeScreenshot()}
        audioBaseUrl="http://127.0.0.1:43210"
        uiLanguage="en"
        quickMode
        onSave={onSave}
        onClose={onClose}
      />,
    );

    // Base editor image requests raw pixels (?raw=1)
    const img = container.querySelector(".annotator-stage img") as HTMLImageElement;
    expect(img.getAttribute("src")).toContain("raw=1");

    // Focusing a toolbar button in quickMode and pressing Enter must NOT save & close HUD
    const arrowBtn = screen.getByRole("button", { name: en.transcript.annotatorToolArrow });
    arrowBtn.focus();
    fireEvent.keyDown(arrowBtn, { key: "Enter" });
    expect(onSave).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();

    // Select Text tool and pointerdown on SVG -> calls preventDefault and keeps popover input open
    const textBtn = screen.getByRole("button", { name: en.transcript.annotatorToolText });
    fireEvent.click(textBtn);
    const svg = container.querySelector(".annotator-svg") as SVGSVGElement;
    const pointerDownEvent = new MouseEvent("pointerdown", {
      bubbles: true,
      cancelable: true,
      button: 0,
      clientX: 40,
      clientY: 40,
    });
    let notCanceled = true;
    act(() => {
      notCanceled = svg.dispatchEvent(pointerDownEvent);
    });
    expect(notCanceled).toBe(false);

    const textInput = screen.getByLabelText(en.transcript.annotatorTextInputLabel);
    fireEvent.change(textInput, { target: { value: "Pinned note" } });

    // Escape inside text popover cancels only the text draft, NOT the whole annotator
    fireEvent.keyDown(textInput, { key: "Escape" });
    expect(screen.queryByLabelText(en.transcript.annotatorTextInputLabel)).toBeNull();
    expect(onClose).not.toHaveBeenCalled();

    // Re-open text popover and press Enter in quickMode -> commits text without closing HUD
    act(() => {
      svg.dispatchEvent(
        new MouseEvent("pointerdown", {
          bubbles: true,
          cancelable: true,
          button: 0,
          clientX: 60,
          clientY: 60,
        }),
      );
    });
    const textInput2 = screen.getByLabelText(en.transcript.annotatorTextInputLabel);
    fireEvent.change(textInput2, { target: { value: "Keep open" } });
    fireEvent.keyDown(textInput2, { key: "Enter" });
    expect(onSave).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    expect(container.querySelector("svg text")?.textContent).toBe("Keep open");

    // Pressing Enter inside the caption input in quickMode DOES save & close
    const captionInput = screen.getByLabelText(en.transcript.annotatorCaptionLabel);
    captionInput.focus();
    fireEvent.keyDown(captionInput, { key: "Enter" });
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it("VBUG-024 & VBUG-082: AskView cancels stream and strips empty placeholder on unmount or pre-chunk stop", async () => {
    function AskHarness({ mounted }: { mounted: boolean }) {
      const [messages, setMessages] = useState<AskChatEntry[]>([]);
      return (
        <div>
          <output data-testid="msg-count">{messages.length}</output>
          <output data-testid="streaming-count">
            {messages.filter((m) => m.streaming).length}
          </output>
          {mounted && (
            <AskView
              view={makeMinimalView()}
              aiConfigured={true}
              messages={messages}
              onMessagesChange={setMessages}
              onOpenSettings={vi.fn()}
              onUpdateSettings={vi.fn().mockResolvedValue(true)}
              onOpenCitation={vi.fn()}
            />
          )}
        </div>
      );
    }

    const { rerender } = render(<AskHarness mounted={true} />);
    const input = screen.getByPlaceholderText(en.ask.placeholder);
    fireEvent.change(input, { target: { value: "What were the action items?" } });
    fireEvent.keyDown(input, { key: "Enter" });

    await waitFor(() => expect(screen.getByTestId("streaming-count").textContent).toBe("1"));

    // Unmount mid-stream -> cancels backend and clears empty streaming placeholder
    rerender(<AskHarness mounted={false} />);
    expect(apiMocks.cancelAsk).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId("streaming-count").textContent).toBe("0");
    expect(screen.getByTestId("msg-count").textContent).toBe("1");

    // Remount -> start another question and click Stop before any chunk arrives
    rerender(<AskHarness mounted={true} />);
    const input2 = screen.getByPlaceholderText(en.ask.placeholder);
    fireEvent.change(input2, { target: { value: "Second question" } });
    fireEvent.keyDown(input2, { key: "Enter" });
    await waitFor(() => expect(screen.getByTestId("streaming-count").textContent).toBe("1"));

    fireEvent.click(screen.getByRole("button", { name: en.ask.stopBtn }));
    expect(screen.getByTestId("streaming-count").textContent).toBe("0");
    // Only the two user messages remain; empty assistant bubble was removed
    expect(screen.getByTestId("msg-count").textContent).toBe("2");
  });

  it("VBUG-086: StorageCleanupDialog portals overlay directly into document.body", () => {
    const dialogRef = createRef<HTMLDivElement>();
    const { container } = render(
      <div className="modal-card modal-card--settings">
        <StorageCleanupDialog
          cleanupDialogRef={dialogRef}
          cleanupLoading={false}
          storageItems={[]}
          selectedCleanupIds={[]}
          selectedCleanupBytes={0}
          confirmingDelete={false}
          setConfirmingDelete={vi.fn()}
          deletingStorage={false}
          cleanupError={null}
          lang="en"
          s={en.settings}
          onClose={vi.fn()}
          toggleCleanupItem={vi.fn()}
          selectUnusedCleanupItems={vi.fn()}
          performCleanupDelete={vi.fn().mockResolvedValue(undefined)}
        />
      </div>,
    );

    expect(container.querySelector(".cleanup-overlay")).toBeNull();
    expect(document.body.querySelector(":scope > .cleanup-overlay")).not.toBeNull();
  });

  it("VBUG-025 & VBUG-084: useExternalScrollClose ignores internal scrolls and usePopoverDismiss consumes Escape in capture phase", () => {
    const onScrollClose = vi.fn();
    const onPopoverClose = vi.fn();
    const onOuterEscape = vi.fn();

    function PopoverHarness() {
      const popRef = useRef<HTMLDivElement>(null);
      useExternalScrollClose(true, popRef, onScrollClose);
      usePopoverDismiss({
        open: true,
        refs: [popRef],
        onClose: onPopoverClose,
      });
      return (
        <div>
          <div data-testid="outside" />
          <div ref={popRef} data-testid="popover">
            <div data-testid="inside" />
          </div>
        </div>
      );
    }

    const outerKeyListener = (e: KeyboardEvent) => {
      if (e.key === "Escape") onOuterEscape();
    };
    window.addEventListener("keydown", outerKeyListener);

    try {
      render(<PopoverHarness />);

      // Scroll inside popover must NOT close it
      act(() => {
        screen
          .getByTestId("inside")
          .dispatchEvent(new Event("scroll", { bubbles: false }));
      });
      expect(onScrollClose).not.toHaveBeenCalled();

      // Scroll outside popover DOES close it
      act(() => {
        screen
          .getByTestId("outside")
          .dispatchEvent(new Event("scroll", { bubbles: false }));
      });
      expect(onScrollClose).toHaveBeenCalledTimes(1);

      // Escape dismisses popover without bubbling to outer window listener
      act(() => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      });
      expect(onPopoverClose).toHaveBeenCalledTimes(1);
      expect(onOuterEscape).not.toHaveBeenCalled();
    } finally {
      window.removeEventListener("keydown", outerKeyListener);
    }
  });
});
