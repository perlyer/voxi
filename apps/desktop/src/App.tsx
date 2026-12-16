import { useEffect, useMemo, useRef, useState, type RefObject } from "react";

import "./styles.css";

import { getCurrentWindow } from "@tauri-apps/api/window";

import {
  checkUpdates,
  getDefaultMicrophone,
  getLiveScreenshotContext,
  importAudioFiles,
  installUpdate,
  pickAndImportAudioFiles,
  saveLiveScreenshotAnnotations,
  type LiveScreenshotContext,
} from "./api";
import { playRecordingCue } from "./audioFeedback";
import { AppShell } from "./components/AppShell";
import { AsciiOverlay } from "./components/AsciiEffects";
import { AskView, type AskChatEntry } from "./components/AskView";
import { BrandMark } from "./components/BrandMark";
import { FailureView } from "./components/FailureView";
import { GraphView } from "./components/GraphView";
import { OnboardingView } from "./components/OnboardingView";
import { ProcessingView } from "./components/ProcessingView";
import { ReadyView } from "./components/ReadyView";
import { RecordingView } from "./components/RecordingView";
import { ScreenshotAnnotator } from "./components/ScreenshotAnnotator";
import {
  aiProfileKey,
  findAiPreset,
  recordRecentModel,
  SettingsModal,
  type SettingsCategory,
} from "./components/SettingsModal";
import { Toast, ToastHost } from "./components/Toast";
import { TranscriptView } from "./components/TranscriptView";
import { WhatsNewModal } from "./components/WhatsNewModal";
import { IconUpload } from "./components/icons";
import { getDemoPreset } from "./demo";
import { useDesktopState } from "./hooks/useDesktopState";
import { getStrings, resolveUiLang } from "./i18n";
import {
  DEFAULT_AI_TEMPLATES,
  isActiveEngineFound,
  type DesktopViewState,
  type SidebarView,
  type UpdateCheckResult,
} from "./model";

const ONBOARDING_DONE_KEY = "voxi.onboarding_completed";
const UI_LANG_KEY = "voxi.ui_language";
const CURRENT_APP_VERSION = "0.5.0";
const IMPORTABLE_AUDIO_EXTENSIONS = new Set([
  "mp3",
  "m4a",
  "mp4",
  "wav",
  "flac",
  "ogg",
  "aiff",
  "aif",
  "aac",
  "mov",
  "webm",
  "opus",
]);

function isImportableAudioPath(path: string): boolean {
  const dot = path.lastIndexOf(".");
  if (dot < 0) return false;
  return IMPORTABLE_AUDIO_EXTENSIONS.has(path.slice(dot + 1).toLowerCase());
}

function readInitialUiLanguage(): string {
  try {
    const saved = window.localStorage.getItem(UI_LANG_KEY);
    if (saved === "ru" || saved === "en") {
      return saved;
    }
  } catch {
    // Ignore storage failures in restricted contexts.
  }
  if (typeof navigator !== "undefined") {
    return navigator.language.toLowerCase().startsWith("en") ? "en" : "ru";
  }
  return "ru";
}

function writeUiLanguage(lang: string): void {
  try {
    window.localStorage.setItem(UI_LANG_KEY, resolveUiLang(lang));
  } catch {
    // Ignore storage failures in restricted contexts.
  }
}

function readOnboardingDone(): boolean {
  try {
    return window.localStorage.getItem(ONBOARDING_DONE_KEY) === "1";
  } catch {
    return false;
  }
}

function writeOnboardingDone(): void {
  try {
    window.localStorage.setItem(ONBOARDING_DONE_KEY, "1");
  } catch {
    // Ignore storage failures in restricted contexts.
  }
}

function shouldAutoOpenOnboarding(view: DesktopViewState): boolean {
  if (readOnboardingDone()) return false;
  if (view.stage !== "ready" || view.recordings.length > 0) return false;
  return (
    !isActiveEngineFound(view) ||
    !view.engine.active_model_installed ||
    view.engine.preflight_issues.length > 0
  );
}

function Stage({
  view,
  desktop,
  activeView,
  askScope,
  askMessages,
  onAskMessagesChange,
  graphRefreshKey,
  defaultMicrophone,
  showOnboarding,
  pendingSeek,
  onSeekConsumed,
  transcriptSearchRef,
  onCompleteOnboarding,
  onStartFromOnboarding,
  onImportAudio,
  onOpenOnboarding,
  onOpenSettings,
  onOpenRecording,
  onOpenCitation,
  onAskAboutCall,
  onCloseAsk,
  onNotify,
}: {
  view: DesktopViewState;
  desktop: ReturnType<typeof useDesktopState>;
  activeView: SidebarView;
  askScope: "all" | "current";
  askMessages: AskChatEntry[];
  onAskMessagesChange: (
    updater: AskChatEntry[] | ((prev: AskChatEntry[]) => AskChatEntry[]),
  ) => void;
  graphRefreshKey: string;
  defaultMicrophone: string | null;
  showOnboarding: boolean;
  pendingSeek: { conversationId: string; ms: number; seq: number } | null;
  onSeekConsumed: () => void;
  transcriptSearchRef: RefObject<HTMLInputElement>;
  onCompleteOnboarding: () => void;
  onStartFromOnboarding: () => void;
  onImportAudio: () => void;
  onOpenOnboarding: () => void;
  onOpenSettings: (category?: SettingsCategory) => void;
  onOpenRecording: (conversationId: string) => void;
  onOpenCitation: (conversationId: string, ms: number) => void;
  onAskAboutCall: () => void;
  onCloseAsk: () => void;
  onNotify: (message: string, isError?: boolean) => void;
}) {
  if (showOnboarding) {
    return (
      <OnboardingView
        view={view}
        pending={desktop.pending === "start"}
        pendingDownload={desktop.pending === "download"}
        onComplete={onCompleteOnboarding}
        onStartRecording={onStartFromOnboarding}
        onImportAudio={onImportAudio}
        onUpdateSettings={desktop.updateSettings}
        onDownloadModel={desktop.downloadModel}
        onDownloadEngine={desktop.downloadEngine}
        onDownloadSherpaEngine={desktop.downloadSherpaEngine}
        onCancelDownload={desktop.cancelDownload}
        onCheckPreflight={desktop.checkPreflight}
        onOpenPermissionSettings={desktop.openPermissionSettings}
      />
    );
  }

  if (view.stage === "recording" && view.recording !== null) {
    return (
      <RecordingView
        recording={view.recording}
        transcriptionMode={view.settings.transcription_mode}
        asrEngine={view.settings.asr_engine}
        pending={desktop.pending === "stop"}
        uiLanguage={view.settings.ui_language}
        platform={view.engine.platform}
        onStop={desktop.stopRecording}
        onCaptureScreenshot={() => void desktop.captureScreenshotNow()}
        onQuickAnnotate={desktop.openQuickAnnotateHud}
        onToggleScreenPause={desktop.toggleScreenCapturePause}
        onOpenPermissionSettings={desktop.openPermissionSettings}
      />
    );
  }

  if (view.stage === "processing" && view.processing !== null) {
    return (
      <ProcessingView
        processing={view.processing}
        asrEngine={view.settings.asr_engine}
        uiLanguage={view.settings.ui_language}
      />
    );
  }

  if (activeView === "ask") {
    return (
      <AskView
        view={view}
        aiConfigured={view.settings.ai.provider !== "disabled"}
        initialScope={askScope}
        messages={askMessages}
        onMessagesChange={onAskMessagesChange}
        onOpenSettings={() => onOpenSettings("ai")}
        onUpdateSettings={desktop.updateSettings}
        onOpenCitation={onOpenCitation}
        onClose={onCloseAsk}
      />
    );
  }

  if (activeView === "graph" && view.settings.show_graph !== false) {
    return (
      <GraphView
        refreshKey={graphRefreshKey}
        uiLanguage={view.settings.ui_language}
        aiConfigured={view.settings.ai.provider !== "disabled"}
        analyzingConversationId={view.analyzing_conversation_id}
        batchProgress={view.batch_progress}
        onOpenRecording={onOpenRecording}
        onAnalyzeRecording={desktop.analyzeRecording}
        onBatchAnalyze={desktop.batchAnalyzeUnanalyzed}
        onCancelBatch={desktop.cancelBatch}
        onOpenSettings={() => onOpenSettings("ai")}
      />
    );
  }

  if (view.stage === "ready") {
    return (
      <ReadyView
        view={view}
        pending={desktop.pending === "start"}
        defaultMicrophone={defaultMicrophone}
        onStart={desktop.startRecording}
        onImportAudio={onImportAudio}
        onOpenSettings={() => onOpenSettings("speech")}
        onOpenOnboarding={onOpenOnboarding}
      />
    );
  }

  if (view.stage === "result_ready") {
    const selectedId = view.selected_conversation_id;
    const selectedRec = view.recordings.find(
      (r) => r.conversation_id === selectedId,
    );
    const canTranscribe =
      isActiveEngineFound(view) && view.engine.active_model_installed;
    const profileKey = aiProfileKey(
      view.settings.ai.provider,
      view.settings.ai.base_url,
    );
    const activePreset = findAiPreset(
      view.settings.ai.provider,
      view.settings.ai.base_url,
    );
    const cachedModels =
      view.settings.ai.profiles?.[profileKey]?.cached_models ?? [];
    const pool = new Set<string>([
      ...cachedModels,
      ...(activePreset?.recommendedModels ?? []),
    ]);
    const aiModelChoices = Array.from(
      new Set([
        ...(view.settings.ai.recent_models ?? []).filter(
          (m) => pool.size === 0 || pool.has(m),
        ),
        ...cachedModels,
        view.settings.ai.model,
        ...(activePreset?.recommendedModels ?? []),
      ].filter((m) => m.trim() !== "")),
    );

    return (
      <TranscriptView
        key={selectedId ?? "none"}
        conversationId={selectedId}
        audioBaseUrl={view.audio_base_url}
        turns={view.turns}
        analysis={view.analysis}
        notes={view.notes ?? []}
        aiTemplates={view.settings.ai.templates ?? DEFAULT_AI_TEMPLATES}
        aiProjectRules={view.settings.ai.project_rules ?? []}
        aiExportFolder={view.settings.ai.export_folder ?? null}
        screenshots={view.screenshots ?? []}
        audioTracks={view.audio_tracks}
        durationMs={selectedRec?.duration_ms ?? 0}
        relatedRecordings={view.related_recordings}
        showGraph={view.settings.show_graph !== false}
        recordingTitle={view.recording_title}
        recordingStatus={selectedRec?.status ?? null}
        canTranscribe={canTranscribe}
        aiConfigured={view.settings.ai.provider !== "disabled"}
        aiSettings={view.settings.ai}
        appleIntelligenceAvailable={view.engine.apple_intelligence_available}
        aiModel={view.settings.ai.model}
        aiModelChoices={aiModelChoices}
        defaultAnalysisPreset={view.settings.ai.analysis_preset ?? "auto"}
        initialTab={getDemoPreset() === "visuals" ? "visuals" : "transcript"}
        analyzing={
          selectedId !== null && view.analyzing_conversation_id === selectedId
        }
        analysisStage={view.analysis_stage}
        initialSeek={
          pendingSeek && pendingSeek.conversationId === selectedId
            ? { ms: pendingSeek.ms, seq: pendingSeek.seq }
            : null
        }
        pending={desktop.pending}
        copyFlashKey={desktop.copyFlashKey}
        pathCopyFlashKey={desktop.pathCopyFlashKey}
        uiLanguage={view.settings.ui_language}
        searchInputRef={transcriptSearchRef}
        onRenameRecording={(title) => {
          if (selectedId) desktop.renameRecording(selectedId, title);
        }}
        onReTranscribe={() => {
          if (selectedId) desktop.reTranscribe(selectedId);
        }}
        onAnalyze={(preset) => {
          if (selectedId) desktop.analyzeRecording(selectedId, preset);
        }}
        onRunTemplates={(templateIds, customPrompt, customTitle) => {
          if (selectedId) {
            desktop.runAiTemplates(selectedId, templateIds, customPrompt, customTitle);
          }
        }}
        onDeleteAiNote={(noteId) => {
          if (selectedId) {
            void desktop.deleteAiNote(selectedId, noteId);
          }
        }}
        onSelectAi={(nextAi) => {
          void desktop.updateSettings({
            ...view.settings,
            ai: nextAi,
          });
        }}
        onChangeAiModel={(model) => {
          if (!model.trim() || model === view.settings.ai.model) return;
          const nextProfiles = {
            ...(view.settings.ai.profiles ?? {}),
            [profileKey]: {
              base_url: view.settings.ai.base_url,
              model,
              api_key: view.settings.ai.api_key,
              cached_models: cachedModels,
            },
          };
          void desktop.updateSettings({
            ...view.settings,
            ai: {
              ...view.settings.ai,
              model,
              profiles: nextProfiles,
              recent_models: recordRecentModel(
                view.settings.ai.recent_models,
                model,
              ),
            },
          });
        }}
        onChangeDefaultPreset={(preset) => {
          if (preset === (view.settings.ai.analysis_preset ?? "auto")) return;
          void desktop.updateSettings({
            ...view.settings,
            ai: {
              ...view.settings.ai,
              analysis_preset: preset,
            },
          });
        }}
        onCancelAnalyze={desktop.cancelAnalysis}
        onSeekConsumed={onSeekConsumed}
        onRenameSpeaker={(oldName, newName) => {
          if (selectedId) desktop.renameSpeaker(selectedId, oldName, newName);
        }}
        onCopyAnalysis={desktop.copyAnalysis}
        onCopyFullNote={desktop.copyFullNote}
        onNotify={onNotify}
        onOpenSettings={onOpenSettings}
        onOpenRecording={onOpenRecording}
        onCopy={desktop.copyTranscript}
        onCopyPath={desktop.copyResultPath}
        onOpenFolder={desktop.openResultFolder}
        onAskAboutCall={onAskAboutCall}
        onSaveScreenshotAnnotations={(shotId, annotations, caption) =>
          selectedId
            ? desktop.updateScreenshotAnnotations(selectedId, shotId, annotations, caption)
            : Promise.resolve(false)
        }
        onSetScreenshotStatus={(shotId, status) => {
          if (selectedId) {
            void desktop.setScreenshotStatus(selectedId, shotId, status);
          }
        }}
        onDeleteScreenshot={(shotId) => {
          if (selectedId) {
            void desktop.deleteScreenshot(selectedId, shotId);
          }
        }}
        onCopyScreenshotImage={(shotId) => {
          if (selectedId) {
            void desktop.copyScreenshotImage(selectedId, shotId);
          }
        }}
        onDescribeScreenshotAi={async (shotId) => {
          if (selectedId) {
            await desktop.analyzeScreenshotVisual(selectedId, shotId);
          }
        }}
      />
    );
  }

  return (
    <FailureView
      message={
        view.error_message ?? getStrings(view.settings.ui_language).defaultError
      }
      uiLanguage={view.settings.ui_language}
      onNewRecording={desktop.startRecording}
      onOpenSettings={onOpenSettings}
      pending={desktop.pending === "start"}
    />
  );
}

function initialSidebarView(): SidebarView {
  const demo = getDemoPreset();
  if (demo === "graph") return "graph";
  if (demo === "ask") return "ask";
  return "library";
}

function QuickAnnotateHud({
  convId,
  shotId,
}: {
  convId: string;
  shotId: string;
}) {
  const [ctx, setCtx] = useState<LiveScreenshotContext | null>(null);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    void getLiveScreenshotContext(convId, shotId)
      .then((res) => {
        if (!cancelled) setCtx(res);
      })
      .catch((e) => {
        if (!cancelled) setErr(e instanceof Error ? e.message : String(e));
      });
    return () => {
      cancelled = true;
    };
  }, [convId, shotId]);

  const closeHud = () => {
    try {
      void getCurrentWindow().close();
    } catch {
      window.close();
    }
  };

  if (err) {
    return (
      <div className="annotator-hud" style={{ padding: 24, color: "#ff6b6b" }}>
        <p>{err}</p>
        <button type="button" className="btn btn--ghost" onClick={closeHud}>
          Close
        </button>
      </div>
    );
  }
  if (!ctx) {
    return (
      <div className="annotator-hud" style={{ alignItems: "center", justifyContent: "center" }}>
        <BrandMark mood="idle" />
      </div>
    );
  }

  return (
    <ScreenshotAnnotator
      conversationId={convId}
      screenshot={ctx.screenshot}
      audioBaseUrl={ctx.audio_base_url}
      uiLanguage={ctx.ui_language}
      quickMode
      onSave={async (annotations, caption) => {
        await saveLiveScreenshotAnnotations(convId, shotId, annotations, caption);
      }}
      onClose={closeHud}
    />
  );
}

export function App() {
  const quickParams =
    typeof window !== "undefined"
      ? new URLSearchParams(window.location.search)
      : null;
  const isQuickHud = quickParams?.get("quickAnnotate") === "1";
  const quickConv = quickParams?.get("conv") ?? "";
  const quickShot = quickParams?.get("shot") ?? "";
  if (isQuickHud && quickConv && quickShot) {
    return <QuickAnnotateHud convId={quickConv} shotId={quickShot} />;
  }
  return <MainApp />;
}

function MainApp() {
  const desktop = useDesktopState();
  const [activeView, setActiveView] = useState<SidebarView>(initialSidebarView);
  const [askScope, setAskScope] = useState<"all" | "current">("all");
  const lastNonAskViewRef = useRef<"library" | "graph">(
    initialSidebarView() === "graph" ? "graph" : "library",
  );
  const [pendingSeek, setPendingSeek] = useState<{
    conversationId: string;
    ms: number;
    seq: number;
  } | null>(null);
  const seekSeqRef = useRef(0);
  const [askMessages, setAskMessages] = useState<AskChatEntry[]>([]);
  const [defaultMicrophone, setDefaultMicrophone] = useState<string | null>(null);
  const [availableUpdate, setAvailableUpdate] =
    useState<UpdateCheckResult | null>(null);
  const sidebarSearchRef = useRef<HTMLInputElement>(null);
  const transcriptSearchRef = useRef<HTMLInputElement>(null);
  const localToastTimerRef = useRef<number | null>(null);
  const autoInstallAttemptedRef = useRef<string | null>(null);
  const notifyLocalRef = useRef<(msg: string, isError?: boolean) => void>(() => {});

  useEffect(() => {
    let active = true;
    const refreshMic = () => {
      void Promise.resolve(getDefaultMicrophone())
        .then((name) => {
          if (active) {
            setDefaultMicrophone(typeof name === "string" && name.trim() ? name : null);
          }
        })
        .catch(() => {});
    };
    refreshMic();
    window.addEventListener("focus", refreshMic);
    return () => {
      active = false;
      window.removeEventListener("focus", refreshMic);
    };
  }, []);

  const autoCheckUpdatesEnabled = desktop.view?.settings.auto_check_updates ?? true;
  const viewLoaded = desktop.view !== null;

  useEffect(() => {
    if (getDemoPreset() !== null || !viewLoaded || !autoCheckUpdatesEnabled) return;
    let active = true;
    const runCheck = () => {
      void Promise.resolve(checkUpdates())
        .then((res) => {
          if (active && !res.error && res.update_available) {
            setAvailableUpdate(res);
          }
        })
        .catch(() => {});
    };
    const timer = window.setTimeout(runCheck, 3000);
    const interval = window.setInterval(runCheck, 6 * 60 * 60 * 1000);
    return () => {
      active = false;
      window.clearTimeout(timer);
      window.clearInterval(interval);
    };
  }, [viewLoaded, autoCheckUpdatesEnabled]);

  useEffect(() => {
    if (getDemoPreset() !== null || !desktop.view) return;
    if (!desktop.view.settings.auto_install_updates) return;
    if (
      desktop.view.stage === "recording" ||
      desktop.view.stage === "processing"
    ) {
      return;
    }
    if (
      !availableUpdate?.update_available ||
      !availableUpdate.can_auto_install ||
      !availableUpdate.download_url ||
      !availableUpdate.asset_name
    ) {
      return;
    }
    const targetVersion = availableUpdate.latest_version ?? availableUpdate.asset_name;
    if (autoInstallAttemptedRef.current === targetVersion) return;
    autoInstallAttemptedRef.current = targetVersion;

    const langStrings = getStrings(desktop.view.settings.ui_language);
    notifyLocalRef.current(langStrings.notices.autoUpdating(targetVersion));
    void Promise.resolve(
      installUpdate(
        availableUpdate.download_url,
        availableUpdate.asset_name,
        availableUpdate.sha256_url ?? null,
      ),
    ).catch((err) => {
      notifyLocalRef.current(
        err instanceof Error ? err.message : String(err),
        true,
      );
    });
  }, [desktop.view, availableUpdate]);

  const [localToast, setLocalToast] = useState<{
    message: string;
    isError: boolean;
  } | null>(null);
  const [draggingAudio, setDraggingAudio] = useState(false);
  const [whatsNewOpen, setWhatsNewOpen] = useState(false);
  const whatsNewCheckedRef = useRef(false);
  const prevStageRef = useRef<DesktopViewState["stage"] | null>(null);
  const [settingsCategory, setSettingsCategory] =
    useState<SettingsCategory | null>(() => {
      const demo = getDemoPreset();
      if (demo === "settings") return "speech";
      if (demo === "settings-screen") return "screen";
      if (demo === "settings-shortcuts") return "shortcuts";
      return null;
    });
  const [onboardingOpen, setOnboardingOpen] = useState(
    () => getDemoPreset() === "onboarding",
  );
  const [onboardingAutoChecked, setOnboardingAutoChecked] = useState(
    () => getDemoPreset() !== null,
  );

  useEffect(() => {
    return () => {
      if (localToastTimerRef.current !== null) {
        window.clearTimeout(localToastTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    if (desktop.view === null) return;
    writeUiLanguage(desktop.view.settings.ui_language);

    const prevStage = prevStageRef.current;
    const nextStage = desktop.view.stage;
    prevStageRef.current = nextStage;
    if (
      desktop.view.settings.audio_feedback_enabled &&
      prevStage !== null &&
      prevStage !== nextStage
    ) {
      if (nextStage === "recording") {
        playRecordingCue("start");
      } else if (prevStage === "recording") {
        playRecordingCue("stop");
      }
    }

    if (
      desktop.view.stage === "recording" ||
      desktop.view.stage === "processing"
    ) {
      setActiveView("library");
    }
    if (desktop.view.settings.show_graph === false && activeView === "graph") {
      lastNonAskViewRef.current = "library";
      setActiveView("library");
    }
    if (!onboardingAutoChecked) {
      setOnboardingAutoChecked(true);
      if (shouldAutoOpenOnboarding(desktop.view)) {
        setOnboardingOpen(true);
      }
    }
    if (!whatsNewCheckedRef.current && getDemoPreset() === null) {
      whatsNewCheckedRef.current = true;
      const s = desktop.view.settings;
      if (s.show_whats_new_on_update !== false) {
        const seen = s.last_seen_version ?? "";
        if (seen === "" && desktop.view.recordings.length === 0) {
          void desktop.updateSettings({
            ...s,
            last_seen_version: CURRENT_APP_VERSION,
          });
        } else if (seen !== CURRENT_APP_VERSION) {
          setWhatsNewOpen(true);
        }
      }
    }
  }, [desktop.view, onboardingAutoChecked, activeView]);

  const latestUiLangRef = useRef<string>("ru");
  latestUiLangRef.current = desktop.view?.settings.ui_language ?? "ru";

  useEffect(() => {
    if (getDemoPreset() !== null) return;
    let disposed = false;
    let unlisten: (() => void) | null = null;
    try {
      const win = getCurrentWindow();
      if (typeof win?.onDragDropEvent === "function") {
        void win
          .onDragDropEvent((event) => {
            if (disposed) return;
            const kind = event.payload.type;
            if (kind === "enter" || kind === "over") {
              setDraggingAudio(true);
            } else if (kind === "leave") {
              setDraggingAudio(false);
            } else if (kind === "drop") {
              setDraggingAudio(false);
              const paths = (event.payload.paths ?? []).filter(
                isImportableAudioPath,
              );
              if (paths.length === 0) return;
              const str = getStrings(latestUiLangRef.current);
              void importAudioFiles(paths)
                .then(() => {
                  notifyLocalRef.current(
                    str.audioImport.imported(paths.length),
                  );
                })
                .catch((err) => {
                  notifyLocalRef.current(
                    str.audioImport.failed(
                      err instanceof Error ? err.message : String(err),
                    ),
                    true,
                  );
                });
            }
          })
          .then((fn) => {
            if (disposed) {
              fn();
            } else {
              unlisten = fn;
            }
          })
          .catch(() => {});
      }
    } catch {
      // Ignore in non-Tauri environments (tests / web preview).
    }
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  const shortcutCtxRef = useRef({
    view: desktop.view,
    activeView,
    onboardingOpen,
    settingsOpen: settingsCategory !== null,
    copyTranscript: desktop.copyTranscript,
  });
  shortcutCtxRef.current = {
    view: desktop.view,
    activeView,
    onboardingOpen,
    settingsOpen: settingsCategory !== null,
    copyTranscript: desktop.copyTranscript,
  };

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (!mod || e.altKey) return;
      const ctx = shortcutCtxRef.current;
      if (!ctx.view) return;

      if (e.key === ",") {
        e.preventDefault();
        setSettingsCategory((cur) => (cur === null ? "speech" : null));
        return;
      }

      if (
        ctx.settingsOpen ||
        ctx.onboardingOpen ||
        document.querySelector('[role="dialog"][aria-modal="true"]') !== null
      ) {
        return;
      }

      const lower = e.key.toLowerCase();
      if (e.shiftKey && lower === "c") {
        if (
          ctx.activeView === "library" &&
          ctx.view.stage === "result_ready" &&
          ctx.view.turns.length > 0
        ) {
          e.preventDefault();
          ctx.copyTranscript();
        }
        return;
      }

      if (!e.shiftKey && lower === "k") {
        if (sidebarSearchRef.current) {
          e.preventDefault();
          sidebarSearchRef.current.focus();
          sidebarSearchRef.current.select();
        }
        return;
      }

      if (!e.shiftKey && lower === "f") {
        if (
          ctx.activeView === "library" &&
          ctx.view.stage === "result_ready" &&
          transcriptSearchRef.current
        ) {
          e.preventDefault();
          transcriptSearchRef.current.focus();
          transcriptSearchRef.current.select();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const graphRefreshKey = useMemo(() => {
    const recs = desktop.view?.recordings ?? [];
    return recs
      .map(
        (r) =>
          `${r.conversation_id}:${r.title}:${r.has_analysis ? 1 : 0}:${r.status}`,
      )
      .join("|");
  }, [desktop.view?.recordings]);

  if (desktop.view === null) {
    const bootStrings = getStrings(readInitialUiLanguage());
    return (
      <main className="app-shell app-shell--empty">
        <div className="app-main">
          <div className="boot-screen" role="status" aria-live="polite">
            <BrandMark className="boot-mark" mood="processing" />
            <h1 className="brand brand--boot">Voxi</h1>
            <p className="boot">{bootStrings.booting}</p>
            <p className="boot-sub">{bootStrings.bootingSubtitle}</p>
            <div className="boot-progress" aria-hidden="true">
              <span className="boot-progress__bar" />
            </div>
          </div>
        </div>
      </main>
    );
  }

  const showOnboarding =
    onboardingOpen &&
    (desktop.view.stage === "ready" || desktop.view.stage === "result_ready");

  const completeOnboarding = () => {
    writeOnboardingDone();
    setOnboardingOpen(false);
  };

  const startFromOnboarding = () => {
    writeOnboardingDone();
    setOnboardingOpen(false);
    desktop.startRecording();
  };

  const appStrings = getStrings(desktop.view.settings.ui_language);

  const notifyLocal = (message: string, isError = false) => {
    if (localToastTimerRef.current !== null) {
      window.clearTimeout(localToastTimerRef.current);
    }
    setLocalToast({ message, isError });
    localToastTimerRef.current = window.setTimeout(() => {
      localToastTimerRef.current = null;
      setLocalToast((cur) => (cur?.message === message ? null : cur));
    }, 3_200);
  };
  notifyLocalRef.current = notifyLocal;

  const handleCopyTranscriptFor = async (conversationId: string) => {
    if (desktop.view?.selected_conversation_id !== conversationId) {
      const ok = await desktop.selectRecording(conversationId);
      if (!ok) return;
    }
    desktop.copyTranscript();
  };

  const handleOpenFolderFor = async (conversationId: string) => {
    if (desktop.view?.selected_conversation_id !== conversationId) {
      const ok = await desktop.selectRecording(conversationId);
      if (!ok) return;
    }
    desktop.openResultFolder();
  };

  const toast =
    desktop.notice !== null ||
    desktop.actionError !== null ||
    localToast !== null ? (
      <ToastHost>
        {desktop.notice !== null && (
          <Toast tone="success" message={desktop.notice} />
        )}
        {desktop.actionError !== null && (
          <Toast
            tone="error"
            message={desktop.actionError}
            closeLabel={appStrings.closeToast}
            onClose={desktop.clearError}
          />
        )}
        {localToast !== null && (
          <Toast
            tone={localToast.isError ? "error" : "success"}
            message={localToast.message}
            closeLabel={appStrings.closeToast}
            onClose={() => setLocalToast(null)}
          />
        )}
      </ToastHost>
    ) : null;

  const selectSidebarView = (next: SidebarView) => {
    if (next !== "ask") {
      lastNonAskViewRef.current = next;
    }
    setActiveView(next);
  };

  const toggleAskView = () => {
    setAskScope("all");
    setActiveView((cur) =>
      cur === "ask" ? lastNonAskViewRef.current : "ask",
    );
  };

  const handleAskAboutCall = () => {
    lastNonAskViewRef.current = "library";
    setAskScope("current");
    setActiveView("ask");
  };

  const handleOpenRecording = (conversationId: string) => {
    lastNonAskViewRef.current = "library";
    setActiveView("library");
    desktop.selectRecording(conversationId);
  };

  const handleOpenCitation = (conversationId: string, ms: number) => {
    seekSeqRef.current += 1;
    setPendingSeek({ conversationId, ms, seq: seekSeqRef.current });
    lastNonAskViewRef.current = "library";
    setActiveView("library");
    if (desktop.view?.selected_conversation_id !== conversationId) {
      desktop.selectRecording(conversationId);
    }
  };

  const openSettings = (category: SettingsCategory = "speech") => {
    setSettingsCategory(category);
  };

  const handleImportAudio = () => {
    if (onboardingOpen) {
      writeOnboardingDone();
      setOnboardingOpen(false);
    }
    void pickAndImportAudioFiles()
      .then((nextView) => {
        if (nextView !== null) {
          notifyLocal(appStrings.audioImport.imported(1));
        }
      })
      .catch((err) => {
        notifyLocal(
          appStrings.audioImport.failed(
            err instanceof Error ? err.message : String(err),
          ),
          true,
        );
      });
  };

  const closeWhatsNew = () => {
    setWhatsNewOpen(false);
    if (desktop.view) {
      void desktop.updateSettings({
        ...desktop.view.settings,
        last_seen_version: CURRENT_APP_VERSION,
      });
    }
  };

  return (
    <>
      <AsciiOverlay
        transitionKey={`${desktop.view.stage}:${activeView}:${showOnboarding ? "onboard" : "main"}:${desktop.view.selected_conversation_id ?? ""}`}
      />
      <AppShell
        view={desktop.view}
        activeView={activeView}
        newRecordingPending={desktop.pending === "start"}
        selectionLocked={
          desktop.view.stage === "recording" ||
          desktop.view.stage === "processing"
        }
        hideSidebar={showOnboarding}
        searchInputRef={sidebarSearchRef}
        onChangeView={selectSidebarView}
        onToggleAsk={toggleAskView}
        onSelectRecording={handleOpenRecording}
        onRenameRecording={desktop.renameRecording}
        onDeleteRecording={desktop.deleteRecording}
        onAnalyzeRecording={(id) => desktop.analyzeRecording(id)}
        onCopyTranscript={(id) => void handleCopyTranscriptFor(id)}
        onOpenFolder={(id) => void handleOpenFolderFor(id)}
        onNewRecording={() => {
          lastNonAskViewRef.current = "library";
          setActiveView("library");
          desktop.startRecording();
        }}
        onImportAudio={handleImportAudio}
        onOpenSettings={openSettings}
        onUpdateSettings={desktop.updateSettings}
        availableUpdate={availableUpdate}
        toast={toast}
      >
        <Stage
          view={desktop.view}
          desktop={desktop}
          activeView={activeView}
          askScope={askScope}
          askMessages={askMessages}
          onAskMessagesChange={setAskMessages}
          graphRefreshKey={graphRefreshKey}
          defaultMicrophone={defaultMicrophone}
          showOnboarding={showOnboarding}
          pendingSeek={pendingSeek}
          onSeekConsumed={() => setPendingSeek(null)}
          transcriptSearchRef={transcriptSearchRef}
          onCompleteOnboarding={completeOnboarding}
          onStartFromOnboarding={startFromOnboarding}
          onImportAudio={handleImportAudio}
          onOpenOnboarding={() => setOnboardingOpen(true)}
          onOpenSettings={openSettings}
          onOpenRecording={handleOpenRecording}
          onOpenCitation={handleOpenCitation}
          onAskAboutCall={handleAskAboutCall}
          onCloseAsk={() => setActiveView(lastNonAskViewRef.current)}
          onNotify={notifyLocal}
        />
      </AppShell>

      {draggingAudio && (
        <div className="drop-audio-overlay" aria-live="polite">
          <div className="drop-audio-overlay__card">
            <span className="drop-audio-overlay__icon" aria-hidden="true">
              <IconUpload />
            </span>
            <p className="drop-audio-overlay__title">
              {appStrings.audioImport.dropTitle}
            </p>
            <p className="drop-audio-overlay__hint">
              {appStrings.audioImport.dropHint}
            </p>
          </div>
        </div>
      )}

      {whatsNewOpen && !showOnboarding && (
        <WhatsNewModal
          version={CURRENT_APP_VERSION}
          uiLanguage={desktop.view.settings.ui_language}
          onClose={closeWhatsNew}
        />
      )}

      {settingsCategory !== null && (
        <SettingsModal
          view={desktop.view}
          pendingDownload={desktop.pending === "download"}
          initialCategory={settingsCategory}
          initialUpdateInfo={availableUpdate}
          onUpdateChecked={(info) =>
            setAvailableUpdate(info.update_available ? info : null)
          }
          onClose={() => setSettingsCategory(null)}
          onSaveSettings={desktop.updateSettings}
          onDownloadModel={desktop.downloadModel}
          onDownloadEngine={desktop.downloadEngine}
          onDownloadSherpaEngine={desktop.downloadSherpaEngine}
          onDeleteStorageItems={desktop.deleteStorageItems}
          onCancelDownload={desktop.cancelDownload}
          onCheckPreflight={desktop.checkPreflight}
          onCopyDiagnostics={desktop.copyDiagnostics}
          onOpenOnboarding={() => setOnboardingOpen(true)}
          onStartLlamaServer={desktop.startLlamaServer}
          onStopLlamaServer={desktop.stopLlamaServer}
          onDownloadLlamaModel={desktop.downloadLlamaModel}
        />
      )}
    </>
  );
}
