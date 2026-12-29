import { useCallback, useEffect, useRef, useState } from "react";

import * as api from "../api";
import { getStrings, localizeBackendError } from "../i18n";
import {
  parseDesktopViewState,
  type AnalysisPreset,
  type AnnotationsV1,
  type AppSettings,
  type DesktopViewState,
  type ModelId,
  type ResultPathKind,
  type ScreenshotStatus,
  type WindowsEngineKind,
} from "../model";

export type PendingAction =
  | "start"
  | "stop"
  | "re_transcribe"
  | "analyze"
  | "delete_ai_note"
  | "update_ai_note"
  | "update_user_notes"
  | "batch"
  | "rename_speaker"
  | "llama"
  | "copy"
  | "copy_analysis"
  | "copy_path"
  | "open_folder"
  | "select_recording"
  | "rename_recording"
  | "set_recording_project"
  | "delete_recording"
  | "update_settings"
  | "download"
  | "preflight"
  | "diagnostics"
  | "screenshot"
  | "screenshot_capture"
  | "screenshot_edit"
  | "screenshot_ai"
  | null;

export interface UseDesktopStateResult {
  view: DesktopViewState | null;
  pending: PendingAction;
  actionError: string | null;
  notice: string | null;
  copyFlashKey: number;
  pathCopyFlashKey: number;
  startRecording: () => void;
  stopRecording: () => void;
  reTranscribe: (conversationId: string) => void;
  analyzeRecording: (conversationId: string, preset?: AnalysisPreset | null) => void;
  runAiTemplates: (
    conversationId: string,
    templateIds: string[],
    customPrompt?: string | null,
    customTitle?: string | null,
  ) => void;
  deleteAiNote: (conversationId: string, noteId: string) => Promise<boolean>;
  updateAiNote: (
    conversationId: string,
    noteId: string,
    markdown: string,
  ) => Promise<boolean>;
  enhanceUserNotes: (conversationId: string) => void;
  updateUserNotes: (conversationId: string, markdown: string) => Promise<boolean>;
  cancelAnalysis: () => void;
  batchAnalyzeUnanalyzed: (preset?: AnalysisPreset | null) => void;
  cancelBatch: () => void;
  renameSpeaker: (conversationId: string, oldSpeaker: string, newSpeaker: string) => Promise<boolean>;
  startLlamaServer: (modelPath: string) => Promise<boolean>;
  stopLlamaServer: () => void;
  downloadLlamaModel: (modelId: string) => void;
  selectRecording: (conversationId: string) => Promise<boolean>;
  renameRecording: (conversationId: string, title: string | null) => void;
  setRecordingProject: (conversationId: string, projectId: string | null) => void;
  deleteRecording: (conversationId: string) => void;
  copyTranscript: (conversationId?: string) => void;
  copyAnalysis: () => void;
  copyFullNote: (noteId?: string) => void;
  copyResultPath: (kind: ResultPathKind) => void;
  openResultFolder: (conversationId?: string) => void;
  updateSettings: (settings: AppSettings, options?: { silent?: boolean }) => Promise<boolean>;
  downloadModel: (modelId: ModelId) => void;
  downloadEngine: (kind: WindowsEngineKind) => void;
  downloadSherpaEngine: () => void;
  downloadDiarizationModel: (modelId: string) => void;
  deleteStorageItems: (itemIds: string[]) => Promise<boolean>;
  cancelDownload: () => void;
  checkPreflight: () => void;
  copyDiagnostics: () => void;
  openPermissionSettings: (kind: "microphone" | "screen_recording") => void;
  captureScreenshotNow: () => Promise<boolean>;
  openQuickAnnotateHud: () => void;
  toggleScreenCapturePause: () => void;
  updateScreenshotAnnotations: (
    conversationId: string,
    screenshotId: string,
    annotations: AnnotationsV1,
    caption: string | null,
  ) => Promise<boolean>;
  setScreenshotStatus: (
    conversationId: string,
    screenshotId: string,
    status: ScreenshotStatus,
  ) => Promise<boolean>;
  deleteScreenshot: (
    conversationId: string,
    screenshotId: string,
  ) => Promise<boolean>;
  copyScreenshotImage: (conversationId: string, screenshotId: string) => Promise<boolean>;
  analyzeScreenshotVisual: (
    conversationId: string,
    screenshotId: string,
  ) => Promise<boolean>;
  clearError: () => void;
}

function scheduleFrame(callback: () => void): () => void {
  if (typeof requestAnimationFrame === "function") {
    const frame = requestAnimationFrame(() => callback());
    return () => cancelAnimationFrame(frame);
  }
  const timer = setTimeout(callback, 0);
  return () => clearTimeout(timer);
}

export function useDesktopState(): UseDesktopStateResult {
  const [view, setView] = useState<DesktopViewState | null>(null);
  const [pending, setPending] = useState<PendingAction>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [noticeState, setNoticeState] = useState<{ message: string; seq: number } | null>(
    null,
  );
  const [copyFlashKey, setCopyFlashKey] = useState(0);
  const [pathCopyFlashKey, setPathCopyFlashKey] = useState(0);

  const pendingCountsRef = useRef<Map<Exclude<PendingAction, null>, number>>(
    new Map(),
  );
  const queuedSettingsRef = useRef<{
    settings: AppSettings;
    silent: boolean;
    resolvers: Array<(ok: boolean) => void>;
  } | null>(null);
  const screenshotEditChainRef = useRef<Promise<boolean>>(Promise.resolve(true));
  const revisionRef = useRef<number>(-1);
  const selectSeqRef = useRef<number>(0);
  const noticeSeqRef = useRef<number>(0);
  const langRef = useRef<string>("ru");
  const lastViewErrorRef = useRef<string | null>(null);

  const showNotice = useCallback((message: string) => {
    noticeSeqRef.current += 1;
    setNoticeState({ message, seq: noticeSeqRef.current });
  }, []);

  const applyRaw = useCallback((raw: unknown) => {
    const parsed = parseDesktopViewState(raw);
    if (parsed === null || parsed.revision <= revisionRef.current) {
      return;
    }
    revisionRef.current = parsed.revision;
    langRef.current = parsed.settings.ui_language;
    if (parsed.error_message !== lastViewErrorRef.current) {
      lastViewErrorRef.current = parsed.error_message;
      if (parsed.error_message !== null && parsed.stage !== "error") {
        setActionError(
          localizeBackendError(parsed.error_message, parsed.settings.ui_language),
        );
      }
    }
    setView(parsed);
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    let buffered: DesktopViewState | null = null;
    let cancelFrame: (() => void) | null = null;

    const flush = () => {
      cancelFrame = null;
      const next = buffered;
      buffered = null;
      if (next !== null && !cancelled) {
        applyRaw(next);
      }
    };

    const receive = (raw: DesktopViewState) => {
      if (buffered === null || raw.revision > buffered.revision) {
        buffered = raw;
      }
      if (cancelFrame === null) {
        cancelFrame = scheduleFrame(flush);
      }
    };

    void (async () => {
      try {
        const fn = await api.subscribeState(receive);
        if (cancelled) {
          fn();
          return;
        }
        unlisten = fn;
        const snapshot = await api.getState();
        if (!cancelled) {
          applyRaw(snapshot);
        }
      } catch (err) {
        if (!cancelled) {
          const msg = err instanceof Error ? err.message : String(err);
          setActionError(localizeBackendError(msg, langRef.current));
        }
      }
    })();

    return () => {
      cancelled = true;
      cancelFrame?.();
      unlisten?.();
    };
  }, [applyRaw]);

  useEffect(() => {
    if (noticeState === null) return;
    const t = window.setTimeout(() => setNoticeState(null), 2400);
    return () => window.clearTimeout(t);
  }, [noticeState]);

  const runAction = useCallback(
    async <T,>(
      action: Exclude<PendingAction, null>,
      fn: () => Promise<T>,
      onSuccess?: (result: T) => void,
    ): Promise<boolean> => {
      const counts = pendingCountsRef.current;
      const hasAction = (key: Exclude<PendingAction, null>) =>
        (counts.get(key) ?? 0) > 0;
      const allowConcurrent =
        action === "select_recording" || action === "screenshot_edit";
      // Guard same-action re-entry (except concurrent/queued actions) and mutually exclusive recording transitions.
      if (
        !allowConcurrent &&
        (hasAction(action) ||
          ((action === "start" || action === "stop") &&
            (hasAction("start") || hasAction("stop"))))
      ) {
        return false;
      }
      counts.set(action, (counts.get(action) ?? 0) + 1);
      setPending(action);
      setActionError(null);
      try {
        const res = await fn();
        onSuccess?.(res);
        return true;
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        setActionError(localizeBackendError(msg, langRef.current));
        return false;
      } finally {
        const nextCount = (counts.get(action) ?? 1) - 1;
        if (nextCount <= 0) {
          counts.delete(action);
        } else {
          counts.set(action, nextCount);
        }
        const remaining = Array.from(counts.keys());
        setPending(remaining.length > 0 ? remaining[remaining.length - 1] : null);
      }
    },
    [],
  );

  const enqueueSettingsUpdate = useCallback(
    (settings: AppSettings, options?: { silent?: boolean }): Promise<boolean> => {
      const silent = Boolean(options?.silent);
      const isInFlight = (pendingCountsRef.current.get("update_settings") ?? 0) > 0;
      if (isInFlight) {
        return new Promise<boolean>((resolve) => {
          const prev = queuedSettingsRef.current;
          queuedSettingsRef.current = {
            settings,
            silent: prev ? prev.silent && silent : silent,
            resolvers: prev ? [...prev.resolvers, resolve] : [resolve],
          };
        });
      }

      const execute = async (
        targetSettings: AppSettings,
        targetSilent: boolean,
      ): Promise<boolean> => {
        const ok = await runAction(
          "update_settings",
          () => api.updateSettings(targetSettings),
          (res) => {
            applyRaw(res);
            langRef.current = targetSettings.ui_language;
            if (!targetSilent) {
              showNotice(getStrings(langRef.current).notices.settingsSaved);
            }
          },
        );
        const queued = queuedSettingsRef.current;
        if (queued !== null) {
          queuedSettingsRef.current = null;
          const nextOk = await execute(queued.settings, queued.silent);
          for (const resolve of queued.resolvers) {
            resolve(nextOk);
          }
        }
        return ok;
      };

      return execute(settings, silent);
    },
    [applyRaw, runAction, showNotice],
  );

  const enqueueScreenshotEdit = useCallback(
    <T,>(
      fn: () => Promise<T>,
      onSuccess?: (result: T) => void,
    ): Promise<boolean> => {
      const run = () => runAction("screenshot_edit", fn, onSuccess);
      const next = screenshotEditChainRef.current.then(run, run);
      screenshotEditChainRef.current = next;
      return next;
    },
    [runAction],
  );

  const reportAsyncError = useCallback((err: unknown) => {
    const msg = err instanceof Error ? err.message : String(err);
    setActionError(localizeBackendError(msg, langRef.current));
  }, []);

  return {
    view,
    pending,
    actionError,
    notice: noticeState?.message ?? null,
    copyFlashKey,
    pathCopyFlashKey,
    startRecording: () => void runAction("start", api.startRecording, applyRaw),
    stopRecording: () => void runAction("stop", api.stopRecording, applyRaw),
    reTranscribe: (id) =>
      void runAction("re_transcribe", () => api.reTranscribe(id), applyRaw),
    analyzeRecording: (id, preset) =>
      void runAction(
        "analyze",
        () =>
          preset !== undefined
            ? api.analyzeRecording(id, preset)
            : api.analyzeRecording(id),
        applyRaw,
      ),
    runAiTemplates: (id, templateIds, customPrompt, customTitle) =>
      void runAction(
        "analyze",
        () => api.runAiTemplates(id, templateIds, customPrompt, customTitle),
        applyRaw,
      ),
    deleteAiNote: (id, noteId) =>
      runAction("delete_ai_note", () => api.deleteAiNote(id, noteId), applyRaw),
    updateAiNote: (id, noteId, markdown) =>
      runAction(
        "update_ai_note",
        () => api.updateAiNote(id, noteId, markdown),
        applyRaw,
      ),
    enhanceUserNotes: (id) =>
      void runAction("analyze", () => api.enhanceUserNotes(id), applyRaw),
    updateUserNotes: (id, markdown) =>
      runAction(
        "update_user_notes",
        () => api.updateUserNotes(id, markdown),
        applyRaw,
      ),
    cancelAnalysis: () => {
      void api.cancelAnalysis().then(applyRaw).catch(reportAsyncError);
    },
    batchAnalyzeUnanalyzed: (preset) =>
      void runAction("batch", () => api.batchAnalyzeUnanalyzed(preset), applyRaw),
    cancelBatch: () => {
      void api.cancelBatch().then(applyRaw).catch(reportAsyncError);
    },
    renameSpeaker: (id, oldSpeaker, newSpeaker) =>
      runAction(
        "rename_speaker",
        () => api.renameSpeaker(id, oldSpeaker, newSpeaker),
        applyRaw,
      ),
    startLlamaServer: (modelPath) =>
      runAction("llama", () => api.startLlamaServer(modelPath), applyRaw),
    stopLlamaServer: () => void runAction("llama", api.stopLlamaServer, applyRaw),
    downloadLlamaModel: (modelId) =>
      void runAction("download", () => api.downloadLlamaModel(modelId), (res) => {
        applyRaw(res);
        showNotice(getStrings(langRef.current).notices.modelDownloaded);
      }),
    selectRecording: (id) => {
      const seq = ++selectSeqRef.current;
      return runAction("select_recording", () => api.selectRecording(id), (res) => {
        if (seq === selectSeqRef.current) {
          applyRaw(res);
        }
      });
    },
    renameRecording: (id, title) =>
      void runAction("rename_recording", () => api.renameRecording(id, title), applyRaw),
    setRecordingProject: (id, projectId) =>
      void runAction(
        "set_recording_project",
        () => api.setRecordingProject(id, projectId),
        applyRaw,
      ),
    deleteRecording: (id) =>
      void runAction("delete_recording", () => api.deleteRecording(id), applyRaw),
    copyTranscript: (conversationId) =>
      void runAction("copy", () => api.copyTranscript(conversationId), () => {
        setCopyFlashKey((k) => k + 1);
      }),
    copyAnalysis: () =>
      void runAction("copy_analysis", api.copyAnalysis, () => {
        showNotice(getStrings(langRef.current).notices.analysisCopied);
      }),
    copyFullNote: (noteId) =>
      void runAction(
        "copy_analysis",
        () => api.copyFullNote(noteId),
        () => {
          showNotice(getStrings(langRef.current).notices.fullNoteCopied);
        },
      ),
    copyResultPath: (kind) =>
      void runAction("copy_path", () => api.copyResultPath(kind), () => {
        setPathCopyFlashKey((k) => k + 1);
      }),
    openResultFolder: (conversationId) =>
      void runAction("open_folder", () => api.openResultFolder(conversationId)),
    updateSettings: (settings, options) =>
      enqueueSettingsUpdate(settings, options),
    downloadModel: (modelId) =>
      void runAction("download", () => api.downloadModel(modelId), (res) => {
        applyRaw(res);
        showNotice(getStrings(langRef.current).notices.modelDownloaded);
      }),
    downloadEngine: (kind) =>
      void runAction("download", () => api.downloadEngine(kind), (res) => {
        applyRaw(res);
        showNotice(getStrings(langRef.current).notices.engineInstalled);
      }),
    downloadSherpaEngine: () =>
      void runAction("download", () => api.downloadSherpaEngine(), (res) => {
        applyRaw(res);
        showNotice(getStrings(langRef.current).notices.sherpaInstalled);
      }),
    downloadDiarizationModel: (modelId) =>
      void runAction(
        "download",
        () => api.downloadDiarizationModel(modelId),
        (res) => {
          applyRaw(res);
          showNotice(getStrings(langRef.current).notices.modelDownloaded);
        },
      ),
    deleteStorageItems: (itemIds) =>
      runAction(
        "download",
        () => api.deleteStorageItems(itemIds),
        (res) => {
          applyRaw(res);
          showNotice(getStrings(langRef.current).notices.storageCleaned);
        },
      ),
    cancelDownload: () => {
      void api.cancelDownload().catch(reportAsyncError);
    },
    checkPreflight: () => void runAction("preflight", api.checkPreflight, applyRaw),
    copyDiagnostics: () =>
      void runAction("diagnostics", api.copyDiagnostics, () => {
        showNotice(getStrings(langRef.current).notices.diagnosticsCopied);
      }),
    openPermissionSettings: (kind) => {
      void api.openPermissionSettings(kind).catch(reportAsyncError);
    },
    captureScreenshotNow: () =>
      runAction("screenshot_capture", api.captureScreenshotNow, () => {
        showNotice(getStrings(langRef.current).notices.screenshotSaved);
      }),
    openQuickAnnotateHud: () => {
      void api.openQuickAnnotateHud().catch(reportAsyncError);
    },
    toggleScreenCapturePause: () =>
      void runAction("screenshot", api.toggleScreenCapturePause, applyRaw),
    updateScreenshotAnnotations: (convId, shotId, annotations, caption) =>
      enqueueScreenshotEdit(
        () => api.updateScreenshotAnnotations(convId, shotId, annotations, caption),
        (res) => {
          applyRaw(res);
          showNotice(getStrings(langRef.current).notices.annotationsSaved);
        },
      ),
    setScreenshotStatus: (convId, shotId, status) =>
      enqueueScreenshotEdit(
        () => api.setScreenshotStatus(convId, shotId, status),
        applyRaw,
      ),
    deleteScreenshot: (convId, shotId) =>
      enqueueScreenshotEdit(
        () => api.deleteScreenshot(convId, shotId),
        (res) => {
          applyRaw(res);
          showNotice(getStrings(langRef.current).notices.screenshotDeleted);
        },
      ),
    copyScreenshotImage: (convId, shotId) =>
      enqueueScreenshotEdit(
        () => api.copyScreenshotImage(convId, shotId),
        () => {
          showNotice(getStrings(langRef.current).notices.screenshotCopied);
        },
      ),
    analyzeScreenshotVisual: (convId, shotId) =>
      runAction(
        "screenshot_ai",
        () => api.analyzeScreenshotVisual(convId, shotId),
        applyRaw,
      ),
    clearError: () => {
      setActionError(null);
    },
  };
}
