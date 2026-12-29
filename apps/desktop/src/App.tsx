import { useEffect, useRef, useState } from "react";

import "./styles.css";

import { getCurrentWindow } from "@tauri-apps/api/window";

import {
  checkUpdates,
  dismissDetectedCall,
  getDefaultMicrophone,
  ignoreCallDetectionApp,
  importAudioFiles,
  installUpdate,
  pickAndImportAudioFiles,
  subscribeCallDetected,
  subscribeSilencePrompt,
} from "./api";
import { playRecordingCue } from "./audioFeedback";
import { AppShell } from "./components/AppShell";
import { AsciiOverlay } from "./components/AsciiEffects";
import { type AskChatEntry } from "./components/AskView";
import { AcousticWaveField, BrandMark } from "./components/BrandMark";
import {
  SettingsModal,
  type SettingsCategory,
} from "./components/SettingsModal";
import { Toast, ToastHost } from "./components/Toast";
import { WhatsNewModal } from "./components/WhatsNewModal";
import { IconUpload } from "./components/icons";
import { getDemoPreset } from "./demo";
import { useDesktopState } from "./hooks/useDesktopState";
import { getStrings, resolveUiLang } from "./i18n";
import {
  APP_VERSION,
  type CallDetectedPayload,
  type DesktopViewState,
  type SidebarView,
  type UpdateCheckResult,
} from "./model";

import {
  isImportableAudioPath,
  initialSidebarView,
  readInitialUiLanguage,
  shouldAutoOpenOnboarding,
  writeOnboardingDone,
  writeUiLanguage,
} from "./app/appStorage";
import { DictationHud } from "./app/DictationHud";
import { QuickAnnotateHud } from "./app/QuickAnnotateHud";
import { Stage } from "./app/StageView";

function BootScreen() {
  const bootStrings = getStrings(readInitialUiLanguage());
  return (
    <main className="app-shell app-shell--empty">
      <div className="app-main">
        <div className="boot-screen" role="status" aria-live="polite">
          <div className="boot-mic-anchor">
            <AcousticWaveField mood="processing" />
            <BrandMark
              className="brand-mark brand-mark--boot"
              showDots={false}
              mood="processing"
            />
          </div>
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

export function App() {
  const quickParams =
    typeof window !== "undefined"
      ? new URLSearchParams(window.location.search)
      : null;
  if (getDemoPreset() === "boot") {
    return <BootScreen />;
  }
  if (quickParams?.get("dictationHud") === "1") {
    return <DictationHud />;
  }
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
  const [detectedCall, setDetectedCall] = useState<CallDetectedPayload | null>(null);
  const [callCountdown, setCallCountdown] = useState<number | null>(null);
  const [silencePromptMinutes, setSilencePromptMinutes] = useState<number | null>(null);
  const startRecRef = useRef(desktop.startRecording);
  startRecRef.current = desktop.startRecording;
  const sidebarSearchRef = useRef<HTMLInputElement>(null);
  const transcriptSearchRef = useRef<HTMLInputElement>(null);
  const settingsRequestCloseRef = useRef<(() => void) | null>(null);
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
    if (desktop.view === null) {
      document.documentElement.lang = resolveUiLang(readInitialUiLanguage());
      return;
    }
    const resolvedLang = resolveUiLang(desktop.view.settings.ui_language);
    document.documentElement.lang = resolvedLang;
    writeUiLanguage(resolvedLang);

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
      setDetectedCall(null);
      setCallCountdown(null);
    } else {
      setSilencePromptMinutes(null);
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
          void desktop.updateSettings(
            {
              ...s,
              last_seen_version: APP_VERSION,
            },
            { silent: true },
          );
        } else if (seen !== APP_VERSION) {
          setWhatsNewOpen(true);
        }
      }
    }
  }, [desktop.view, onboardingAutoChecked]);

  useEffect(() => {
    if (!detectedCall) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (document.querySelector('[role="dialog"][aria-modal="true"]') !== null) {
        return;
      }
      const key = detectedCall.session_key;
      setDetectedCall(null);
      setCallCountdown(null);
      void dismissDetectedCall(key).catch(() => {});
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [detectedCall]);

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
              const allPaths = event.payload.paths ?? [];
              const paths = allPaths.filter(isImportableAudioPath);
              const skipped = allPaths.length - paths.length;
              const str = getStrings(latestUiLangRef.current);
              if (paths.length === 0) {
                if (allPaths.length > 0) {
                  notifyLocalRef.current(
                    str.audioImport.unsupportedFiles(allPaths.length),
                    true,
                  );
                }
                return;
              }
              void importAudioFiles(paths)
                .then(() => {
                  const message =
                    skipped > 0
                      ? `${str.audioImport.imported(paths.length)} (${str.audioImport.unsupportedFiles(skipped)})`
                      : str.audioImport.imported(paths.length);
                  notifyLocalRef.current(message);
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

      const modalOpen =
        document.querySelector('[role="dialog"][aria-modal="true"]') !== null;

      if (e.code === "Comma" || e.key === ",") {
        if (ctx.onboardingOpen || (modalOpen && !ctx.settingsOpen)) {
          return;
        }
        e.preventDefault();
        if (ctx.settingsOpen) {
          if (settingsRequestCloseRef.current) {
            settingsRequestCloseRef.current();
          } else {
            setSettingsCategory(null);
          }
        } else {
          setSettingsCategory("speech");
        }
        return;
      }

      if (ctx.settingsOpen || ctx.onboardingOpen || modalOpen) {
        return;
      }

      const lower = e.key.toLowerCase();
      if (e.shiftKey && (e.code === "KeyC" || lower === "c")) {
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

      if (!e.shiftKey && (e.code === "KeyK" || lower === "k")) {
        if (sidebarSearchRef.current) {
          e.preventDefault();
          sidebarSearchRef.current.focus();
          sidebarSearchRef.current.select();
        }
        return;
      }

      if (!e.shiftKey && (e.code === "KeyF" || lower === "f")) {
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

  useEffect(() => {
    if (getDemoPreset() !== null) return;
    let disposed = false;
    let unlistenCall: (() => void) | null = null;
    let unlistenSilence: (() => void) | null = null;
    void subscribeCallDetected((payload) => {
      if (disposed) return;
      setDetectedCall(payload);
      setCallCountdown(
        typeof payload.auto_start_secs === "number" && payload.auto_start_secs > 0
          ? payload.auto_start_secs
          : null,
      );
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenCall = fn;
      })
      .catch(() => {});
    void subscribeSilencePrompt((silentSecs) => {
      if (!disposed) {
        setSilencePromptMinutes(Math.max(1, Math.round(silentSecs / 60)));
      }
    })
      .then((fn) => {
        if (disposed) fn();
        else unlistenSilence = fn;
      })
      .catch(() => {});
    return () => {
      disposed = true;
      unlistenCall?.();
      unlistenSilence?.();
    };
  }, []);

  useEffect(() => {
    if (!detectedCall || callCountdown === null) return;
    if (callCountdown <= 0) {
      setDetectedCall(null);
      setCallCountdown(null);
      setActiveView("library");
      startRecRef.current();
      return;
    }
    const timer = window.setTimeout(() => {
      setCallCountdown((cur) => (cur !== null ? cur - 1 : null));
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [detectedCall, callCountdown]);

  if (desktop.view === null) {
    return <BootScreen />;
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

  const handleCopyTranscriptFor = (conversationId: string) => {
    desktop.copyTranscript(conversationId);
  };

  const handleOpenFolderFor = (conversationId: string) => {
    desktop.openResultFolder(conversationId);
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

  const toggleAskView = () => {
    setAskScope("all");
    setActiveView((cur) => (cur === "ask" ? "library" : "ask"));
  };

  const handleAskAboutCall = () => {
    setAskScope("current");
    setActiveView("ask");
  };

  const handleOpenRecording = (conversationId: string) => {
    setActiveView("library");
    desktop.selectRecording(conversationId);
  };

  const handleOpenCitation = (conversationId: string, ms: number) => {
    seekSeqRef.current += 1;
    setPendingSeek({ conversationId, ms, seq: seekSeqRef.current });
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
    const prevCount = desktop.view?.recordings.length ?? 0;
    void pickAndImportAudioFiles()
      .then((nextView) => {
        if (nextView !== null) {
          const added = Math.max(1, nextView.recordings.length - prevCount);
          notifyLocal(appStrings.audioImport.imported(added));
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
      void desktop.updateSettings(
        {
          ...desktop.view.settings,
          last_seen_version: APP_VERSION,
        },
        { silent: true },
      );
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
        onToggleAsk={toggleAskView}
        onSelectRecording={handleOpenRecording}
        onOpenCitation={handleOpenCitation}
        onRenameRecording={desktop.renameRecording}
        onSetRecordingProject={desktop.setRecordingProject}
        onDeleteRecording={desktop.deleteRecording}
        onAnalyzeRecording={(id) => desktop.analyzeRecording(id)}
        onBatchAnalyze={() => desktop.batchAnalyzeUnanalyzed()}
        onCancelBatch={desktop.cancelBatch}
        onCopyTranscript={(id) => void handleCopyTranscriptFor(id)}
        onOpenFolder={(id) => void handleOpenFolderFor(id)}
        onNewRecording={() => {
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
          defaultMicrophone={defaultMicrophone}
          showOnboarding={showOnboarding}
          pendingSeek={pendingSeek}
          onSeekConsumed={() => setPendingSeek(null)}
          transcriptSearchRef={transcriptSearchRef}
          silencePromptMinutes={silencePromptMinutes}
          onDismissSilencePrompt={() => setSilencePromptMinutes(null)}
          onCompleteOnboarding={completeOnboarding}
          onStartFromOnboarding={startFromOnboarding}
          onImportAudio={handleImportAudio}
          onOpenOnboarding={() => setOnboardingOpen(true)}
          onOpenSettings={openSettings}
          onOpenCitation={handleOpenCitation}
          onAskAboutCall={handleAskAboutCall}
          onCloseAsk={() => setActiveView("library")}
          onNotify={notifyLocal}
        />
      </AppShell>

      {detectedCall && desktop.view.stage !== "recording" && (
        <div
          className="call-detect-banner"
          role="region"
          aria-label={appStrings.settings.callDetectedTitle(detectedCall.app_name)}
          aria-live="polite"
        >
          <div className="call-detect-banner__head">
            <span className="status-dot status-dot--live" aria-hidden="true" />
            <strong className="call-detect-banner__title">
              {appStrings.settings.callDetectedTitle(detectedCall.app_name)}
            </strong>
          </div>
          {callCountdown !== null && (
            <p className="call-detect-banner__countdown">
              {appStrings.settings.callDetectedAutoCountdown(callCountdown)}
            </p>
          )}
          <div className="call-detect-banner__actions">
            <button
              type="button"
              className="btn btn--primary btn--compact"
              onClick={() => {
                setDetectedCall(null);
                setCallCountdown(null);
                setActiveView("library");
                desktop.startRecording();
              }}
            >
              <span>{appStrings.settings.callDetectedRecordBtn}</span>
            </button>
            {callCountdown !== null ? (
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={() => {
                  const key = detectedCall.session_key;
                  setDetectedCall(null);
                  setCallCountdown(null);
                  void dismissDetectedCall(key).catch(() => {});
                }}
              >
                <span>{appStrings.settings.callDetectedCancelAutoBtn}</span>
              </button>
            ) : (
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={() => {
                  const key = detectedCall.session_key;
                  setDetectedCall(null);
                  void dismissDetectedCall(key).catch(() => {});
                }}
              >
                <span>{appStrings.settings.callDetectedSkipBtn}</span>
              </button>
            )}
            <button
              type="button"
              className="btn btn--subtle btn--compact"
              onClick={() => {
                const app = detectedCall.app_name;
                setDetectedCall(null);
                setCallCountdown(null);
                void ignoreCallDetectionApp(app).catch((err) => {
                  notifyLocalRef.current(
                    err instanceof Error ? err.message : String(err),
                    true,
                  );
                });
              }}
            >
              <span>{appStrings.settings.callDetectedIgnoreBtn(detectedCall.app_name)}</span>
            </button>
          </div>
        </div>
      )}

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
          version={APP_VERSION}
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
          requestCloseRef={settingsRequestCloseRef}
          onSaveSettings={desktop.updateSettings}
          onDownloadModel={desktop.downloadModel}
          onDownloadEngine={desktop.downloadEngine}
          onDownloadSherpaEngine={desktop.downloadSherpaEngine}
          onDownloadDiarizationModel={desktop.downloadDiarizationModel}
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
