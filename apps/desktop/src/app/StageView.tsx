import type { RefObject } from "react";

import { AskView, type AskChatEntry } from "../components/AskView";
import { FailureView } from "../components/FailureView";
import { OnboardingView } from "../components/OnboardingView";
import { ProcessingView } from "../components/ProcessingView";
import { ReadyView } from "../components/ReadyView";
import { RecordingView } from "../components/RecordingView";
import type { SettingsCategory } from "../components/SettingsModal";
import { TranscriptView } from "../components/TranscriptView";
import { getDemoPreset } from "../demo";
import type { useDesktopState } from "../hooks/useDesktopState";
import { getStrings } from "../i18n";
import {
  defaultAiTemplatesForLang,
  isActiveEngineFound,
  type DesktopViewState,
  type SidebarView,
} from "../model";

export function Stage({
  view,
  desktop,
  activeView,
  askScope,
  askMessages,
  onAskMessagesChange,
  defaultMicrophone,
  showOnboarding,
  pendingSeek,
  onSeekConsumed,
  transcriptSearchRef,
  silencePromptMinutes = null,
  onDismissSilencePrompt,
  onCompleteOnboarding,
  onStartFromOnboarding,
  onImportAudio,
  onOpenOnboarding,
  onOpenSettings,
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
  defaultMicrophone: string | null;
  showOnboarding: boolean;
  pendingSeek: { conversationId: string; ms: number; seq: number } | null;
  onSeekConsumed: () => void;
  transcriptSearchRef: RefObject<HTMLInputElement>;
  silencePromptMinutes?: number | null;
  onDismissSilencePrompt?: () => void;
  onCompleteOnboarding: () => void;
  onStartFromOnboarding: () => void;
  onImportAudio: () => void;
  onOpenOnboarding: () => void;
  onOpenSettings: (category?: SettingsCategory) => void;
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
        onUpdateSettings={(settings) =>
          desktop.updateSettings(settings, { silent: true })
        }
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
        shortcuts={view.settings.shortcuts}
        silencePromptMinutes={silencePromptMinutes}
        onDismissSilencePrompt={onDismissSilencePrompt}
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
        onNotify={onNotify}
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

    return (
      <TranscriptView
        key={selectedId ?? "none"}
        conversationId={selectedId}
        audioBaseUrl={view.audio_base_url}
        turns={view.turns}
        analysis={view.analysis}
        notes={view.notes ?? []}
        userNotes={view.user_notes ?? ""}
        attendees={view.attendees ?? []}
        aiTemplates={
          view.settings.ai.templates ??
          defaultAiTemplatesForLang(view.settings.ui_language)
        }
        aiProjectRules={view.settings.ai.project_rules ?? []}
        aiExportFolder={view.settings.ai.export_folder ?? null}
        screenshots={view.screenshots ?? []}
        audioTracks={view.audio_tracks}
        durationMs={selectedRec?.duration_ms ?? 0}
        recordingTitle={view.recording_title}
        recordingStatus={selectedRec?.status ?? null}
        canTranscribe={canTranscribe}
        aiConfigured={view.settings.ai.provider !== "disabled"}
        aiSettings={view.settings.ai}
        appleIntelligenceAvailable={view.engine.apple_intelligence_available}
        aiModel={view.settings.ai.model}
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
        onUpdateAiNote={(noteId, markdown) => {
          if (selectedId) {
            return desktop.updateAiNote(selectedId, noteId, markdown);
          }
          return Promise.resolve(false);
        }}
        onUpdateUserNotes={(markdown) => {
          if (selectedId) {
            return desktop.updateUserNotes(selectedId, markdown);
          }
          return Promise.resolve(false);
        }}
        onEnhanceUserNotes={() => {
          if (selectedId) {
            desktop.enhanceUserNotes(selectedId);
          }
        }}
        onSelectAi={(nextAi) => {
          void desktop.updateSettings({
            ...view.settings,
            ai: nextAi,
          });
        }}
        onCancelAnalyze={desktop.cancelAnalysis}
        onSeekConsumed={onSeekConsumed}
        onRenameSpeaker={(oldName, newName) => {
          if (selectedId) desktop.renameSpeaker(selectedId, oldName, newName);
        }}
        onCopyAnalysis={desktop.copyAnalysis}
        onCopyFullNote={(noteId) => desktop.copyFullNote(noteId)}
        onNotify={onNotify}
        onOpenSettings={onOpenSettings}
        onCopy={() => desktop.copyTranscript()}
        onCopyPath={desktop.copyResultPath}
        onOpenFolder={() => desktop.openResultFolder()}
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
      onOpenSettings={() => onOpenSettings("speech")}
      pending={desktop.pending === "start"}
    />
  );
}

