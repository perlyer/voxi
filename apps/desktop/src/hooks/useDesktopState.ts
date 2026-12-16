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
  | "batch"
  | "rename_speaker"
  | "llama"
  | "copy"
  | "copy_analysis"
  | "copy_path"
  | "open_folder"
  | "select_recording"
  | "rename_recording"
  | "delete_recording"
  | "update_settings"
  | "download"
  | "preflight"
  | "diagnostics"
  | "screenshot"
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
  cancelAnalysis: () => void;
  batchAnalyzeUnanalyzed: (preset?: AnalysisPreset | null) => void;
  cancelBatch: () => void;
  renameSpeaker: (conversationId: string, oldSpeaker: string, newSpeaker: string) => Promise<boolean>;
  startLlamaServer: (modelPath: string) => Promise<boolean>;
  stopLlamaServer: () => void;
  downloadLlamaModel: (modelId: string) => void;
  selectRecording: (conversationId: string) => Promise<boolean>;
  renameRecording: (conversationId: string, title: string | null) => void;
  deleteRecording: (conversationId: string) => void;
  copyTranscript: () => void;
  copyAnalysis: () => void;
  copyFullNote: () => void;
  copyResultPath: (kind: ResultPathKind) => void;
  openResultFolder: () => void;
  updateSettings: (settings: AppSettings) => Promise<boolean>;
  downloadModel: (modelId: ModelId) => void;
  downloadEngine: (kind: WindowsEngineKind) => void;
  downloadSherpaEngine: () => void;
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
  const [notice, setNotice] = useState<string | null>(null);
  const [copyFlashKey, setCopyFlashKey] = useState(0);
  const [pathCopyFlashKey, setPathCopyFlashKey] = useState(0);

  const pendingSetRef = useRef<Set<Exclude<PendingAction, null>>>(new Set());
  const revisionRef = useRef<number>(-1);
  const langRef = useRef<string>("ru");
  const lastViewErrorRef = useRef<string | null>(null);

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
    if (notice === null) return;
    const t = window.setTimeout(() => setNotice(null), 2400);
    return () => window.clearTimeout(t);
  }, [notice]);

  const runAction = useCallback(
    async <T,>(
      action: Exclude<PendingAction, null>,
      fn: () => Promise<T>,
      onSuccess?: (result: T) => void,
    ): Promise<boolean> => {
      const active = pendingSetRef.current;
      // Only guard same-action re-entry or mutually exclusive recording transitions.
      if (
        active.has(action) ||
        ((action === "start" || action === "stop") &&
          (active.has("start") || active.has("stop")))
      ) {
        return false;
      }
      active.add(action);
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
        active.delete(action);
        const remaining = Array.from(active);
        setPending(remaining.length > 0 ? remaining[remaining.length - 1] : null);
      }
    },
    [],
  );

  const reportAsyncError = useCallback((err: unknown) => {
    const msg = err instanceof Error ? err.message : String(err);
    setActionError(localizeBackendError(msg, langRef.current));
  }, []);

  return {
    view,
    pending,
    actionError,
    notice,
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
      runAction("analyze", () => api.deleteAiNote(id, noteId), applyRaw),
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
        setNotice(getStrings(langRef.current).notices.modelDownloaded);
      }),
    selectRecording: (id) =>
      runAction("select_recording", () => api.selectRecording(id), applyRaw),
    renameRecording: (id, title) =>
      void runAction("rename_recording", () => api.renameRecording(id, title), applyRaw),
    deleteRecording: (id) =>
      void runAction("delete_recording", () => api.deleteRecording(id), applyRaw),
    copyTranscript: () =>
      void runAction("copy", api.copyTranscript, () => {
        setCopyFlashKey((k) => k + 1);
      }),
    copyAnalysis: () =>
      void runAction("copy_analysis", api.copyAnalysis, () => {
        setNotice(getStrings(langRef.current).notices.analysisCopied);
      }),
    copyFullNote: () =>
      void runAction("copy_analysis", api.copyFullNote, () => {
        setNotice(getStrings(langRef.current).notices.fullNoteCopied);
      }),
    copyResultPath: (kind) =>
      void runAction("copy_path", () => api.copyResultPath(kind), () => {
        setPathCopyFlashKey((k) => k + 1);
      }),
    openResultFolder: () => void runAction("open_folder", api.openResultFolder),
    updateSettings: (settings) =>
      runAction("update_settings", () => api.updateSettings(settings), (res) => {
        applyRaw(res);
        langRef.current = settings.ui_language;
        setNotice(getStrings(langRef.current).notices.settingsSaved);
      }),
    downloadModel: (modelId) =>
      void runAction("download", () => api.downloadModel(modelId), (res) => {
        applyRaw(res);
        setNotice(getStrings(langRef.current).notices.modelDownloaded);
      }),
    downloadEngine: (kind) =>
      void runAction("download", () => api.downloadEngine(kind), (res) => {
        applyRaw(res);
        setNotice(getStrings(langRef.current).notices.engineInstalled);
      }),
    downloadSherpaEngine: () =>
      void runAction("download", () => api.downloadSherpaEngine(), (res) => {
        applyRaw(res);
        setNotice(getStrings(langRef.current).notices.sherpaInstalled);
      }),
    deleteStorageItems: (itemIds) =>
      runAction(
        "download",
        () => api.deleteStorageItems(itemIds),
        (res) => {
          applyRaw(res);
          setNotice(getStrings(langRef.current).notices.storageCleaned);
        },
      ),
    cancelDownload: () => {
      void api.cancelDownload().catch(reportAsyncError);
    },
    checkPreflight: () => void runAction("preflight", api.checkPreflight, applyRaw),
    copyDiagnostics: () =>
      void runAction("diagnostics", api.copyDiagnostics, () => {
        setNotice(getStrings(langRef.current).notices.diagnosticsCopied);
      }),
    openPermissionSettings: (kind) => {
      void api.openPermissionSettings(kind).catch(reportAsyncError);
    },
    captureScreenshotNow: () =>
      runAction("screenshot", api.captureScreenshotNow, () => {
        setNotice(getStrings(langRef.current).notices.screenshotSaved);
      }),
    openQuickAnnotateHud: () => {
      void api.openQuickAnnotateHud().catch(reportAsyncError);
    },
    toggleScreenCapturePause: () =>
      void runAction("screenshot", api.toggleScreenCapturePause, applyRaw),
    updateScreenshotAnnotations: (convId, shotId, annotations, caption) =>
      runAction(
        "screenshot",
        () => api.updateScreenshotAnnotations(convId, shotId, annotations, caption),
        (res) => {
          applyRaw(res);
          setNotice(getStrings(langRef.current).notices.annotationsSaved);
        },
      ),
    setScreenshotStatus: (convId, shotId, status) =>
      runAction(
        "screenshot",
        () => api.setScreenshotStatus(convId, shotId, status),
        applyRaw,
      ),
    deleteScreenshot: (convId, shotId) =>
      runAction(
        "screenshot",
        () => api.deleteScreenshot(convId, shotId),
        (res) => {
          applyRaw(res);
          setNotice(getStrings(langRef.current).notices.screenshotDeleted);
        },
      ),
    copyScreenshotImage: (convId, shotId) =>
      runAction(
        "screenshot",
        () => api.copyScreenshotImage(convId, shotId),
        () => {
          setNotice(getStrings(langRef.current).notices.screenshotCopied);
        },
      ),
    analyzeScreenshotVisual: (convId, shotId) =>
      runAction(
        "screenshot",
        () => api.analyzeScreenshotVisual(convId, shotId),
        applyRaw,
      ),
    clearError: () => {
      lastViewErrorRef.current = null;
      setActionError(null);
    },
  };
}
