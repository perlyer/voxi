import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";

import { openExternalUrl } from "../api";
import {
  AI_PRESETS,
  aiProfileKey,
  findAiPreset,
  recordRecentModel,
  type AiPreset,
} from "../aiProviders";
export { AI_PRESETS, aiProfileKey, findAiPreset, recordRecentModel, type AiPreset };
import { FOCUSABLE_SELECTOR, useFocusTrap } from "../hooks/useFocusTrap";
import { handleTabListKeyDown } from "../hooks/useTabListKeys";
import { getStrings } from "../i18n";
import {
  APP_VERSION,
  defaultScreenCaptureSettings,
  formatStorageSize,
  isActiveEngineFound,
  type AsrEngine,
  type BackendMode,
} from "../model";
import {
  IconClose,
  IconCpu,
  IconGitHub,
  IconKeyboard,
  IconList,
  IconMic,
  IconMonitor,
  IconPlug,
  IconShield,
  IconSliders,
  IconSparkles,
  IconUsers,
  IconWaveform,
} from "./icons";
import { AiTab } from "./settings/AiTab";
import { DiarizationTab } from "./settings/DiarizationTab";
import { DictationTab } from "./settings/DictationTab";
import { GeneralTab } from "./settings/GeneralTab";
import { IntegrationsTab } from "./settings/IntegrationsTab";
import { RecordingTab } from "./settings/RecordingTab";
import { ScreenCaptureTab } from "./settings/ScreenCaptureTab";
import { ShortcutsTab } from "./settings/ShortcutsTab";
import { SpeechTab } from "./settings/SpeechTab";
import { StorageCleanupDialog } from "./settings/StorageCleanupDialog";
import { SystemTab } from "./settings/SystemTab";
import { TemplatesTab } from "./settings/TemplatesTab";
import {
  CUSTOM_AI_MODEL_VALUE,
  normalizeSettingsCategory,
  VOXI_GITHUB_URL,
  type SettingsCategory,
  type SettingsModalProps,
} from "./settings/types";
import { useAiSettingsActions } from "./settings/useAiSettingsActions";
import { useSettingsDraft } from "./settings/useSettingsDraft";
import { useSystemMaintenance } from "./settings/useSystemMaintenance";
import {
  computeDownloadPercent,
  filterVisibleAsrModels,
  resolveActiveMicInfo,
  useAudioInputs,
  type AsrModelFilter,
} from "./settingsShared";

export type { SettingsCategory, SettingsModalProps };

export function SettingsModal({
  view,
  pendingDownload,
  initialCategory = "speech",
  initialUpdateInfo = null,
  onUpdateChecked,
  onClose,
  requestCloseRef,
  onSaveSettings,
  onDownloadModel,
  onDownloadEngine,
  onDownloadSherpaEngine,
  onDownloadDiarizationModel,
  onDeleteStorageItems,
  onCancelDownload,
  onCheckPreflight,
  onCopyDiagnostics,
  onOpenOnboarding,
  onStartLlamaServer,
  onStopLlamaServer,
  onDownloadLlamaModel,
}: SettingsModalProps) {
  const defaultScreen = defaultScreenCaptureSettings(view.engine.platform);
  const [category, setCategory] = useState<SettingsCategory>(() =>
    normalizeSettingsCategory(initialCategory),
  );
  useEffect(() => {
    setCategory(normalizeSettingsCategory(initialCategory));
  }, [initialCategory]);

  const [modelFilter, setModelFilter] = useState<AsrModelFilter>("recommended");
  const audioInputs = useAudioInputs();
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const contentRef = useRef<HTMLDivElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const cleanupDialogRef = useRef<HTMLDivElement>(null);
  const aiEndpointResetRef = useRef<() => void>(() => {});
  const beforeSelectProviderRef = useRef<() => void>(() => {});
  const aiCheckModelsRef = useRef<readonly string[] | undefined>(undefined);

  useLayoutEffect(() => {
    if (contentRef.current) {
      contentRef.current.scrollTop = 0;
    }
  }, [category]);

  const maintenance = useSystemMaintenance({
    view,
    initialUpdateInfo,
    mountedRef,
    onUpdateChecked,
    onDeleteStorageItems,
  });

  const draftState = useSettingsDraft({
    view,
    requestCloseRef,
    cleanupOpen: maintenance.cleanupOpen,
    deletingStorage: maintenance.deletingStorage,
    onCloseCleanup: maintenance.closeCleanupDialog,
    onClose,
    onSaveSettings,
    onAiEndpointReset: () => aiEndpointResetRef.current(),
    onBeforeSelectProvider: () => beforeSelectProviderRef.current(),
    aiCheckModels: aiCheckModelsRef.current,
  });

  const lang = draftState.draft.ui_language;
  const s = getStrings(lang).settings;

  const aiActions = useAiSettingsActions({
    category,
    draft: draftState.draft,
    setDraft: draftState.setDraft,
    draftAiRef: draftState.draftAiRef,
    hasChangesRef: draftState.hasChangesRef,
    rebaseBaselinePendingRef: draftState.rebaseBaselinePendingRef,
    mountedRef,
    llamaStatus: view.llama,
    appliedNoteText: s.aiConfigApplied,
    onUpdateAi: draftState.updateAi,
    onApplyProposalSettings: draftState.applySettingsFromProposal,
    onStartLlamaServer,
  });

  aiEndpointResetRef.current = aiActions.resetEndpointState;
  beforeSelectProviderRef.current = aiActions.resetBeforeSelectProvider;
  aiCheckModelsRef.current = aiActions.aiCheck?.models;

  useEffect(() => {
    const prevFocused =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const container = dialogRef.current;
    if (container && !container.contains(prevFocused)) {
      const firstFocusable = container.querySelector<HTMLElement>(FOCUSABLE_SELECTOR);
      firstFocusable?.focus();
    }
    return () => {
      prevFocused?.focus?.();
    };
  }, []);

  useFocusTrap(dialogRef, !maintenance.cleanupOpen, {
    ignoreSelector: ".select-menu__popover, .ai-model-picker-popover",
    restoreFocus: false,
    autoFocusFirst: false,
  });
  useFocusTrap(cleanupDialogRef, maintenance.cleanupOpen, {
    ignoreSelector: ".select-menu__popover, .ai-model-picker-popover",
    restoreFocus: true,
    autoFocusFirst: true,
  });

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      if (maintenance.cleanupOpen) {
        if (!maintenance.deletingStorage) {
          maintenance.closeCleanupDialog();
        }
        return;
      }
      if (draftState.confirmDiscardOpen) {
        draftState.setConfirmDiscardOpen(false);
        return;
      }
      if (draftState.hasChanges) {
        draftState.setConfirmDiscardOpen(true);
        return;
      }
      onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose, maintenance, draftState]);

  const { draft } = draftState;
  const languages = [
    { code: "auto", label: s.autoDetect },
    { code: "ru", label: "Русский" },
    { code: "en", label: "English" },
    { code: "uk", label: "Українська" },
    { code: "de", label: "Deutsch" },
    { code: "es", label: "Español" },
    { code: "fr", label: "Français" },
  ];

  const download = view.engine.download_progress;
  const downloadPercent = computeDownloadPercent(download);

  const backendOptions: Array<{ value: BackendMode; label: string }> =
    view.engine.platform === "macos"
      ? [
          { value: "auto", label: s.backendAutoMac },
          { value: "metal", label: s.backendMetal },
          { value: "cpu", label: s.backendCpu },
        ]
      : [
          { value: "auto", label: s.backendAutoOther },
          { value: "cuda", label: s.backendCuda },
          { value: "cpu", label: s.backendCpu },
        ];

  const activeEngine: AsrEngine = draft.asr_engine ?? "universal";
  const isUniversal = activeEngine === "universal";
  const isGigaAm = activeEngine === "giga_am";
  const activeEngineReady = isActiveEngineFound({
    ...view,
    settings: draft,
  });
  const activeEnginePath = isUniversal
    ? "transcribe-cpp"
    : isGigaAm
      ? view.engine.sherpa_path
      : view.engine.whisper_path;
  const visibleModels = filterVisibleAsrModels(
    activeEngine,
    modelFilter,
    draft.model_id,
    view.engine.installed_models,
  );

  const { isBluetooth: activeMicIsBluetooth } = resolveActiveMicInfo(
    audioInputs,
    draft.preferred_microphone,
  );

  const activeAiPresets =
    draft.ai.provider === "disabled" || draft.ai.provider === "apple_intelligence"
      ? []
      : AI_PRESETS[draft.ai.provider];
  const matchedPreset = activeAiPresets.find(
    (p) =>
      p.base_url.replace(/\/+$/, "") === draft.ai.base_url.replace(/\/+$/, ""),
  );

  const activeProfileKey = aiProfileKey(draft.ai.provider, draft.ai.base_url);
  const activeProfileCachedModels =
    draft.ai.profiles?.[activeProfileKey]?.cached_models ?? [];

  const aiModelChoices = useMemo(() => {
    const unique = new Set<string>();
    const list: Array<{ value: string; label: string }> = [];
    const availablePool = new Set<string>([
      ...(aiActions.aiCheck?.models ?? []),
      ...activeProfileCachedModels,
      ...(matchedPreset?.recommendedModels ?? []),
    ]);
    const addModel = (id: string, badge?: string) => {
      const trimmed = id.trim();
      if (!trimmed || unique.has(trimmed)) return;
      unique.add(trimmed);
      list.push({
        value: trimmed,
        label: badge ? `${trimmed} · ${badge}` : trimmed,
      });
    };

    for (const id of draft.ai.recent_models ?? []) {
      if (availablePool.size === 0 || availablePool.has(id)) {
        addModel(id, s.aiRecentPrefix);
      }
    }
    for (const id of aiActions.aiCheck?.models ?? []) {
      addModel(id);
    }
    for (const id of activeProfileCachedModels) {
      addModel(id);
    }
    for (const id of matchedPreset?.recommendedModels ?? []) {
      addModel(id);
    }
    if (!aiActions.customAiModelMode && draft.ai.model.trim()) {
      addModel(draft.ai.model);
    }
    list.push({ value: CUSTOM_AI_MODEL_VALUE, label: s.aiModelCustomOption });
    return list;
  }, [
    aiActions.aiCheck?.models,
    activeProfileCachedModels,
    matchedPreset?.recommendedModels,
    draft.ai.recent_models,
    aiActions.customAiModelMode,
    draft.ai.model,
    s.aiModelCustomOption,
    s.aiRecentPrefix,
  ]);

  const navGroups: Array<{
    label: string;
    items: Array<{
      id: SettingsCategory;
      label: string;
      icon: JSX.Element;
      alert?: boolean;
    }>;
  }> = [
    {
      label: s.navGroups.capture,
      items: [
        { id: "recording", label: s.categories.recording, icon: <IconMic /> },
        { id: "speech", label: s.categories.speech, icon: <IconCpu /> },
        {
          id: "diarization",
          label: s.categories.diarization,
          icon: <IconUsers />,
        },
        {
          id: "dictation",
          label: s.categories.dictation,
          icon: <IconWaveform />,
        },
        { id: "screen", label: s.categories.screen, icon: <IconMonitor /> },
      ],
    },
    {
      label: s.navGroups.ai,
      items: [
        { id: "ai", label: s.categories.ai, icon: <IconSparkles /> },
        { id: "templates", label: s.categories.templates, icon: <IconList /> },
        {
          id: "integrations",
          label: s.categories.integrations,
          icon: <IconPlug />,
        },
      ],
    },
    {
      label: s.navGroups.system,
      items: [
        {
          id: "shortcuts",
          label: s.categories.shortcuts,
          icon: <IconKeyboard />,
        },
        { id: "general", label: s.categories.general, icon: <IconSliders /> },
        {
          id: "system",
          label: s.categories.system,
          icon: <IconShield />,
          alert:
            view.engine.preflight_issues.length > 0 ||
            Boolean(maintenance.updateInfo?.update_available),
        },
      ],
    },
  ];

  const currentVersion = maintenance.updateInfo?.current_version ?? APP_VERSION;

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={s.dialogLabel}
      onClick={(e) => {
        if (e.target === e.currentTarget && !maintenance.cleanupOpen) {
          draftState.requestClose();
        }
      }}
    >
      <div className="modal-card modal-card--settings" ref={dialogRef}>
        <header className="modal-header">
          <h2>{s.title}</h2>
          <button
            type="button"
            className="modal-close-btn"
            aria-label={s.closeLabel}
            title={s.closeTitle}
            onClick={draftState.requestClose}
          >
            <IconClose />
          </button>
        </header>

        {download && (
          <div className="download-banner download-banner--pinned">
            <div className="download-banner__head">
              <strong>{s.downloading(download.item)}</strong>
              <span className="download-banner__meta">
                <span>
                  {formatStorageSize(download.received_bytes, lang)}
                  {download.total_bytes > 0
                    ? ` / ${formatStorageSize(download.total_bytes, lang)} (${downloadPercent}%)`
                    : ""}
                </span>
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  onClick={onCancelDownload}
                >
                  {s.cancelDownload}
                </button>
              </span>
            </div>
            <div className="processing-progress">
              <div
                className="processing-progress__fill"
                style={{ width: `${downloadPercent}%` }}
              />
            </div>
          </div>
        )}

        <div className="settings-layout">
          <nav
            className="settings-nav"
            role="tablist"
            aria-label={s.navLabel}
            onKeyDown={(e) => handleTabListKeyDown(e, { vertical: true })}
          >
            {navGroups.map((group) => (
              <div key={group.label} className="settings-nav__group">
                <span className="settings-nav__group-label" aria-hidden="true">
                  {group.label}
                </span>
                {group.items.map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    role="tab"
                    aria-selected={category === item.id}
                    className={`settings-nav__item${category === item.id ? " is-active" : ""}`}
                    onClick={() => setCategory(item.id)}
                  >
                    <span className="settings-nav__icon" aria-hidden="true">
                      {item.icon}
                    </span>
                    <span className="settings-nav__label">{item.label}</span>
                    {item.alert && (
                      <span className="settings-nav__dot" aria-hidden="true" />
                    )}
                  </button>
                ))}
              </div>
            ))}
          </nav>

          <div className="settings-content" ref={contentRef} role="tabpanel">
            {category === "recording" && (
              <RecordingTab
                view={view}
                draft={draft}
                setDraft={draftState.setDraft}
                audioInputs={audioInputs}
                activeMicIsBluetooth={activeMicIsBluetooth}
                s={s}
              />
            )}

            {category === "speech" && (
              <SpeechTab
                view={view}
                draft={draft}
                setDraft={draftState.setDraft}
                vocabText={draftState.vocabText}
                setVocabText={draftState.setVocabText}
                languages={languages}
                backendOptions={backendOptions}
                activeEngine={activeEngine}
                isUniversal={isUniversal}
                isGigaAm={isGigaAm}
                activeEngineReady={activeEngineReady}
                activeEnginePath={activeEnginePath}
                visibleModels={visibleModels}
                modelFilter={modelFilter}
                setModelFilter={setModelFilter}
                download={download}
                downloadPercent={downloadPercent}
                pendingDownload={pendingDownload}
                s={s}
                selectAsrEngine={draftState.selectAsrEngine}
                onDownloadModel={onDownloadModel}
                onDownloadEngine={onDownloadEngine}
                onDownloadSherpaEngine={onDownloadSherpaEngine}
                openCleanupDialog={maintenance.openCleanupDialog}
              />
            )}

            {category === "diarization" && (
              <DiarizationTab
                view={view}
                draft={draft}
                setDraft={draftState.setDraft}
                download={download}
                downloadPercent={downloadPercent}
                pendingDownload={pendingDownload}
                onDownloadSherpaEngine={onDownloadSherpaEngine}
                onDownloadDiarizationModel={onDownloadDiarizationModel}
                s={s}
              />
            )}

            {category === "dictation" && (
              <DictationTab
                draft={draft}
                setDraft={draftState.setDraft}
                platform={view.engine.platform}
                setCategory={setCategory}
                s={s}
              />
            )}

            {category === "ai" && (
              <AiTab
                view={view}
                draft={draft}
                setDraft={draftState.setDraft}
                updateAi={draftState.updateAi}
                selectAiProvider={draftState.selectAiProvider}
                aiCheck={aiActions.aiCheck}
                testingAi={aiActions.testingAi}
                startingLlama={aiActions.startingLlama}
                showLocalApiKey={aiActions.showLocalApiKey}
                setShowLocalApiKey={aiActions.setShowLocalApiKey}
                customAiModelMode={aiActions.customAiModelMode}
                setCustomAiModelMode={aiActions.setCustomAiModelMode}
                localProbes={aiActions.localProbes}
                autoPickedModel={aiActions.autoPickedModel}
                matchedPreset={matchedPreset}
                aiModelChoices={aiModelChoices}
                effectiveGgufPath={aiActions.effectiveGgufPath}
                lang={lang}
                download={download}
                pendingDownload={pendingDownload}
                onResetPresetState={aiActions.resetBeforeSelectProvider}
                runAiTest={aiActions.runAiTest}
                handleStartLlama={aiActions.handleStartLlama}
                onStopLlamaServer={onStopLlamaServer}
                onDownloadLlamaModel={onDownloadLlamaModel}
                aiConfigInput={aiActions.aiConfigInput}
                setAiConfigInput={aiActions.setAiConfigInput}
                aiConfigBusy={aiActions.aiConfigBusy}
                aiConfigError={aiActions.aiConfigError}
                aiConfigProposal={aiActions.aiConfigProposal}
                setAiConfigProposal={aiActions.setAiConfigProposal}
                aiConfigAppliedNote={aiActions.aiConfigAppliedNote}
                runAiConfigProposal={aiActions.runAiConfigProposal}
                applyAiConfigProposal={aiActions.applyAiConfigProposal}
                s={s}
              />
            )}

            {category === "templates" && (
              <TemplatesTab
                draft={draft}
                setDraft={draftState.setDraft}
                updateAi={draftState.updateAi}
                selectedTemplateId={draftState.selectedTemplateId}
                setSelectedTemplateId={draftState.setSelectedTemplateId}
                selectedRuleId={draftState.selectedRuleId}
                setSelectedRuleId={draftState.setSelectedRuleId}
                ruleKeywordsText={draftState.ruleKeywordsText}
                setRuleKeywordsText={draftState.setRuleKeywordsText}
                mountedRef={mountedRef}
                s={s}
              />
            )}

            {category === "integrations" && (
              <IntegrationsTab
                draft={draft}
                setDraft={draftState.setDraft}
                platform={view.engine.platform}
                agentPrompt={aiActions.agentPrompt}
                agentPromptVisible={aiActions.agentPromptVisible}
                setAgentPromptVisible={aiActions.setAgentPromptVisible}
                agentPromptCopied={aiActions.agentPromptCopied}
                mcpSnippet={aiActions.mcpSnippet}
                mcpVisible={aiActions.mcpVisible}
                setMcpVisible={aiActions.setMcpVisible}
                mcpCopied={aiActions.mcpCopied}
                copyAgentPrompt={aiActions.copyAgentPrompt}
                copyMcpConfig={aiActions.copyMcpConfig}
                s={s}
              />
            )}

            {category === "screen" && (
              <ScreenCaptureTab
                draft={draft}
                setDraft={draftState.setDraft}
                defaultScreen={defaultScreen}
                excludedApps={draftState.excludedApps}
                setExcludedApps={draftState.setExcludedApps}
                excludedAppInput={draftState.excludedAppInput}
                setExcludedAppInput={draftState.setExcludedAppInput}
                diskBudgetText={draftState.diskBudgetText}
                setDiskBudgetText={draftState.setDiskBudgetText}
                retentionDaysText={draftState.retentionDaysText}
                setRetentionDaysText={draftState.setRetentionDaysText}
                addExcludedApps={draftState.addExcludedApps}
                removeExcludedApp={draftState.removeExcludedApp}
                s={s}
              />
            )}

            {category === "shortcuts" && (
              <ShortcutsTab
                view={view}
                draft={draft}
                setDraft={draftState.setDraft}
                recordingShortcutKey={draftState.recordingShortcutKey}
                setRecordingShortcutKey={draftState.setRecordingShortcutKey}
                setCategory={setCategory}
                s={s}
              />
            )}

            {category === "general" && (
              <GeneralTab
                draft={draft}
                setDraft={draftState.setDraft}
                onOpenOnboarding={onOpenOnboarding}
                onClose={onClose}
                s={s}
              />
            )}

            {category === "system" && (
              <SystemTab
                view={view}
                draft={draft}
                setDraft={draftState.setDraft}
                updateInfo={maintenance.updateInfo}
                checkingUpdates={maintenance.checkingUpdates}
                installingUpdate={maintenance.installingUpdate}
                updateRestarting={maintenance.updateRestarting}
                updateBlockedBySession={maintenance.updateBlockedBySession}
                updateError={maintenance.updateError}
                runUpdateCheck={maintenance.runUpdateCheck}
                runInstallUpdate={maintenance.runInstallUpdate}
                onCheckPreflight={onCheckPreflight}
                onCopyDiagnostics={onCopyDiagnostics}
                openCleanupDialog={maintenance.openCleanupDialog}
                s={s}
              />
            )}
          </div>
        </div>

        {draftState.confirmDiscardOpen && (
          <div className="settings-unsaved-bar" role="alert">
            <span>{s.unsavedTitle}</span>
            <div className="settings-unsaved-bar__actions">
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={() => draftState.setConfirmDiscardOpen(false)}
              >
                {s.keepEditingBtn}
              </button>
              <button
                type="button"
                className="btn btn--danger btn--compact"
                onClick={() => {
                  draftState.setConfirmDiscardOpen(false);
                  onClose();
                }}
              >
                {s.discardBtn}
              </button>
              <button
                type="button"
                className="btn btn--primary btn--compact"
                onClick={() => void draftState.saveAndClose(aiActions.aiCheck)}
              >
                {s.save}
              </button>
            </div>
          </div>
        )}

        <footer className="modal-footer modal-footer--split">
          <div className="modal-footer__meta">
            <span className="modal-version">{s.versionLabel(currentVersion)}</span>
            <span className="modal-footer__sep" aria-hidden="true">
              ·
            </span>
            <button
              type="button"
              className="modal-github-link"
              title={s.githubTitle}
              onClick={() =>
                void Promise.resolve(openExternalUrl(VOXI_GITHUB_URL)).catch(() => {})
              }
            >
              <IconGitHub />
              <span>GitHub</span>
            </button>
          </div>
          <div className="modal-footer__tools">
            <button
              type="button"
              className="btn btn--ghost"
              onClick={draftState.requestClose}
            >
              <span>{s.cancel}</span>
            </button>
            <button
              type="button"
              className="btn btn--primary"
              onClick={() => void draftState.saveAndClose(aiActions.aiCheck)}
            >
              <span>{s.save}</span>
            </button>
          </div>
        </footer>

        {maintenance.cleanupOpen && (
          <StorageCleanupDialog
            cleanupDialogRef={cleanupDialogRef}
            cleanupLoading={maintenance.cleanupLoading}
            storageItems={maintenance.storageItems}
            selectedCleanupIds={maintenance.selectedCleanupIds}
            selectedCleanupBytes={maintenance.selectedCleanupBytes}
            confirmingDelete={maintenance.confirmingDelete}
            setConfirmingDelete={maintenance.setConfirmingDelete}
            deletingStorage={maintenance.deletingStorage}
            cleanupError={maintenance.cleanupError}
            lang={lang}
            s={s}
            onClose={maintenance.closeCleanupDialog}
            toggleCleanupItem={maintenance.toggleCleanupItem}
            selectUnusedCleanupItems={maintenance.selectUnusedCleanupItems}
            performCleanupDelete={maintenance.performCleanupDelete}
          />
        )}
      </div>
    </div>
  );
}
