import type {
  AiProvider,
  AnalysisPreset,
  AsrEngine,
  EntityKind,
  ModelId,
  ResultPathKind,
} from "./model";

export type UiLang = "ru" | "en";

export function resolveUiLang(code: string | null | undefined): UiLang {
  return code === "en" ? "en" : "ru";
}

export function localizeBackendError(raw: string, langCode?: string | null): string {
  const isEn = resolveUiLang(langCode) === "en";
  const trimmed = raw.trim();
  if (trimmed === "AI_EMPTY_REASONING_LIMIT") {
    return isEn
      ? "The AI model used its entire output budget on internal reasoning. Try increasing output tokens, choosing a non-reasoning model, or re-running."
      : "Модель ИИ потратила весь лимит ответа на внутренние размышления. Попробуйте повторить разбор или выбрать не-reasoning модель.";
  }
  if (trimmed === "AI_CONTENT_FILTERED") {
    return isEn
      ? "The AI provider blocked the response via content filter."
      : "Провайдер ИИ заблокировал ответ фильтром контента.";
  }
  if (trimmed.startsWith("AI_REFUSAL:")) {
    const detail = trimmed.slice("AI_REFUSAL:".length).trim();
    return isEn ? `AI refused to respond: ${detail}` : `Модель ИИ отказала в ответе: ${detail}`;
  }
  if (trimmed === "AI response returned empty text" || trimmed.startsWith("AI response returned empty text")) {
    return isEn
      ? "The AI model returned an empty response. Try running again or switching the model in Settings."
      : "Модель ИИ вернула пустой ответ. Попробуйте запустить разбор ещё раз или выберите другую модель в Настройках.";
  }
  if (
    trimmed === "AI_NO_JSON_OBJECT" ||
    trimmed === "AI response did not contain a JSON object"
  ) {
    return isEn
      ? "The AI model returned an invalid summary format instead of JSON. Try running again or switching to another model."
      : "Модель ИИ вернула ответ в некорректном формате вместо JSON. Попробуйте повторить разбор или выбрать другую модель.";
  }
  if (trimmed === "AI analysis is disabled in Settings") {
    return isEn
      ? "AI analysis is disabled. Enable Local or Cloud AI in Settings."
      : "ИИ-разбор выключен. Включите локальный или облачный ИИ в Настройках.";
  }
  if (trimmed === "No transcript turns available to analyze") {
    return isEn
      ? "There are no transcript turns to analyze."
      : "В записи нет реплик для анализа ИИ.";
  }
  return trimmed;
}

export interface UiStrings {
  booting: string;
  bootingSubtitle: string;
  defaultError: string;
  closeToast: string;
  notices: {
    settingsSaved: string;
    modelDownloaded: string;
    engineInstalled: string;
    sherpaInstalled: string;
    storageCleaned: string;
    diagnosticsCopied: string;
    analysisCopied: string;
    fullNoteCopied: string;
    screenshotSaved: string;
    annotationsSaved: string;
    screenshotCopied: string;
    autoUpdating: (v: string) => string;
  };
  sidebar: {
    sidebarLabel: string;
    recordingsLabel: string;
    viewRecordings: string;
    viewGraph: string;
    askVoxi: string;
    asrMenuLabel: string;
    asrMenuEmpty: string;
    asrOpenSettings: string;
    renameInputLabel: (title: string) => string;
    settingsTooltip: string;
    deletePrompt: string;
    deleteBtn: string;
    cancelBtn: string;
    renameBtn: string;
    newRecording: string;
    settings: string;
    updateBadge: (v: string) => string;
    searchPlaceholder: string;
    clearSearch: string;
    noSearchMatches: string;
    aiAnalyzedBadge: string;
    analyzeAction: string;
    copyTranscriptAction: string;
    revealFolderAction: string;
    statusAnalyzing: string;
    statusError: string;
    statusUntranscribed: string;
  };
  ready: {
    screenLabel: string;
    subtitle: string;
    setupHintPrefix: string;
    setupHintLink: string;
    startRecording: string;
    settings: string;
    setupWizard: string;
    activeMicLabel: (name: string) => string;
  };
  onboarding: {
    screenLabel: string;
    skip: string;
    back: string;
    next: string;
    finish: string;
    startFirstRecording: string;
    steps: [string, string, string, string];
    welcomeTag: string;
    welcomeTitle: string;
    welcomeCopy: string;
    featureDualTrackTitle: string;
    featureDualTrackDesc: string;
    featureLocalTitle: string;
    featureLocalDesc: string;
    languageLabel: string;
    envTag: string;
    envTitle: string;
    envCopy: string;
    engineReadyLabel: (path: string | null, binaryName?: string) => string;
    engineMissingLabel: string;
    macInstallHint: string;
    micPermissionBtn: string;
    screenPermissionBtn: string;
    recheckBtn: string;
    envAllGood: string;
    modelTag: string;
    modelTitle: string;
    modelCopy: string;
    doneTag: string;
    doneTitle: string;
    doneCopy: string;
    doneEngineLabel: string;
    doneModelLabel: string;
    doneModeLabel: string;
    doneNeedsSetup: string;
  };
  recording: {
    screenLabel: string;
    status: string;
    liveSuffix: string;
    liveSuffixGigaAm: string;
    microphone: string;
    systemAudio: string;
    active: string;
    silent: string;
    silenceWarningMic: string;
    silenceWarningSys: string;
    silenceWarningBoth: string;
    checkPermissions: string;
    dismissWarning: string;
    liveFeedLabel: string;
    liveFeedTitle: string;
    liveFeedEmpty: string;
    stop: string;
    screenActive: string;
    screenPaused: string;
    screenExcluded: string;
    screenCount: (count: number) => string;
    snapBtn: string;
    annotateBtn: string;
    pauseScreenBtn: string;
    resumeScreenBtn: string;
  };
  processing: {
    screenLabel: string;
    localWhisper: string;
    localGigaAm: string;
    segmentProgress: (done: number, total: number) => string;
  };
  failure: {
    screenLabel: string;
    label: string;
    newRecording: string;
    settings: string;
  };
  transcript: {
    screenLabel: string;
    titlePlaceholder: string;
    saveTitleLabel: string;
    toolbarLabel: string;
    transcribe: string;
    reTranscribe: string;
    reTranscribeTooltipReady: string;
    reTranscribeTooltipSetup: string;
    copyLabel: string;
    copyTitle: string;
    copied: string;
    openFolder: string;
    searchPlaceholder: string;
    searchCount: (shown: number, total: number) => string;
    clearSearch: string;
    emptyRecorded: string;
    emptyNoSpeech: string;
    transcribeNow: string;
    setupWhisper: string;
    noSearchResults: (query: string) => string;
    copyPathLabel: string;
    copyPathTitle: string;
    copyPathMenuLabel: string;
    copyPathChoices: Record<ResultPathKind, string>;
    tabTranscript: string;
    tabAnalysis: string;
    tabVisuals: string;
    visualsEmpty: string;
    visualsEmptyHint: string;
    visualsConfigureBtn: string;
    visualsPromote: string;
    visualsDismiss: string;
    visualsPinned: string;
    visualsAuto: string;
    visualsManual: string;
    visualsInlineToggle: string;
    visualsAnnotationsCount: (n: number) => string;
    filmstripTitle: (n: number) => string;
    filmstripEmpty: string;
    annotatorTitle: string;
    annotatorToolSelect: string;
    annotatorToolArrow: string;
    annotatorToolRect: string;
    annotatorToolPen: string;
    annotatorToolHighlight: string;
    annotatorToolText: string;
    annotatorToolRedactPixel: string;
    annotatorToolRedactSolid: string;
    annotatorUndo: string;
    annotatorRedo: string;
    annotatorDelete: string;
    annotatorCaptionPlaceholder: string;
    annotatorTextPrompt: string;
    annotatorJumpAudio: string;
    annotatorCopyImage: string;
    annotatorDescribeAi: string;
    annotatorDescribingAi: string;
    annotatorSave: string;
    annotatorSaveClose: string;
    annotatorClose: string;
    annotatorQuickHint: string;
    annotatorPrev: string;
    annotatorNext: string;
    annotatorZoomIn: string;
    annotatorZoomOut: string;
    annotatorZoomReset: string;
    annotatorZoomSlider: string;
    annotatorFilmstripLabel: string;
    analyzeBtn: string;
    reAnalyzeBtn: string;
    analysisPresetLabel: string;
    analysisPresets: Record<AnalysisPreset, string>;
    renameSpeakerHint: string;
    renameSpeakerSave: string;
    renameSpeakerCancel: string;
    analyzeTooltipReady: string;
    analyzeTooltipSetup: string;
    analyzingTitle: string;
    analyzingCopy: string;
    analysisStagePart: (stage: string) => string;
    cancelAnalyzeBtn: string;
    followPlayback: string;
    copyTurn: string;
    copyActionsBtn: string;
    actionsCopied: string;
    analysisEmptyCopy: string;
    analysisEmptyAction: string;
    analysisSetupAction: string;
    analysisCopyBtn: string;
    copyAllBtn: string;
    aiModelLabel: string;
    analysisApplyTitle: string;
    analysisModelLabel: string;
    analysisSummaryHeading: string;
    analysisKeyPointsHeading: string;
    analysisJumpHint: string;
    analysisActionsHeading: string;
    analysisNoActions: string;
    analysisEntitiesHeading: string;
    relatedCallsHeading: string;
    openRelatedCall: string;
    jumpPlayTurn: string;
    playerLabel: string;
    play: string;
    pause: string;
    trackYou: string;
    trackOther: string;
    muteTrack: (label: string) => string;
    unmuteTrack: (label: string) => string;
    speedLabel: string;
    audioUnavailable: string;
    entityKinds: Record<"project" | "person" | "company" | "topic", string>;
    exportObsidian: string;
    obsidianExported: (path: string) => string;
    askAboutCall: string;
    speakerFilterAll: string;
    speakerFilterLabel: string;
  };
  settings: {
    dialogLabel: string;
    title: string;
    closeLabel: string;
    closeTitle: string;
    downloading: (item: string) => string;
    cancelDownload: string;
    asrEngineLabel: string;
    asrEngines: Record<AsrEngine, string>;
    asrEngineHints: Record<AsrEngine, string>;
    engineHeading: string;
    gigaAmHeading: string;
    engineStatusReady: string;
    engineStatusMissing: string;
    engineBinaryLabel: string;
    engineMissingHint: string;
    gigaAmMissingHint: string;
    downloadCpu: string;
    downloadCuda: string;
    downloadSherpa: (sizeMb: number) => string;
    customPathLabel: string;
    customSherpaPathLabel: string;
    customPathPlaceholderAuto: string;
    modelHeading: string;
    paramsHeading: string;
    modelMb: string;
    modelSummary: Record<ModelId, string>;
    activeBadge: string;
    selectBtn: string;
    downloadBtn: string;
    downloadingInline: string;
    modeLabel: string;
    modeLive: string;
    modePostCall: string;
    languageLabel: string;
    gigaAmLanguageNote: string;
    autoDetect: string;
    backendLabel: string;
    backendAutoMac: string;
    backendAutoOther: string;
    backendMetal: string;
    backendCuda: string;
    backendCpu: string;
    vocabLabel: string;
    aiHeading: string;
    aiProviderLabel: string;
    aiProviders: Record<AiProvider, string>;
    aiPresetsLabel: string;
    aiBaseUrlLabel: string;
    aiModelLabel: string;
    aiModelSearchPlaceholder: string;
    aiModelCustomOption: string;
    aiModelCustomLabel: string;
    aiFetchModelsTitle: string;
    localDetectedBadge: string;
    aiRecentPrefix: string;
    aiAutoPickedNotice: (model: string) => string;
    aiApiKeyLabel: string;
    aiApiKeyPlaceholder: string;
    aiApiKeyOptionalToggle: string;
    aiAutoAnalyzeLabel: string;
    aiAutoAnalyzeHint: string;
    aiAutoTitleLabel: string;
    aiAutoTitleHint: string;
    aiTestBtn: string;
    aiTesting: string;
    aiPresetLabel: string;
    aiPresets: Record<AnalysisPreset, string>;
    llamaHeading: string;
    llamaStatusRunning: string;
    llamaStatusReady: string;
    llamaStatusMissing: string;
    llamaBinaryLabel: string;
    llamaMissingHint: string;
    llamaActiveModelLabel: string;
    llamaSelectModelPlaceholder: string;
    llamaCustomGgufLabel: string;
    llamaCustomGgufPlaceholder: string;
    llamaStartBtn: string;
    llamaStopBtn: string;
    llamaCatalogHeading: string;
    llamaDownloadBtn: (sizeMb: number) => string;
    llamaDownloadedTag: string;
    globalShortcutLabel: string;
    globalShortcutHint: string;
    cleanupOpenBtn: string;
    cleanupSystemHeading: string;
    cleanupSystemDesc: string;
    cleanupSystemBtn: string;
    cleanupTitle: string;
    cleanupDesc: string;
    cleanupLoading: string;
    cleanupEmpty: string;
    cleanupSelectUnused: string;
    cleanupDeleteBtn: (sizeText: string) => string;
    cleanupConfirmTitle: (count: number, sizeText: string) => string;
    cleanupConfirmCancel: string;
    cleanupConfirmApply: string;
    cleanupActiveTag: string;
    cleanupKinds: Record<"model" | "engine" | "cache", string>;
    githubTitle: string;
    checkEnv: string;
    diagnostics: string;
    diagnosticsTitle: string;
    setupWizard: string;
    save: string;
    cancel: string;
    navLabel: string;
    categories: {
      speech: string;
      screen: string;
      ai: string;
      shortcuts: string;
      general: string;
      system: string;
    };
    screenHeading: string;
    screenDesc: string;
    screenPrivacyHeading: string;
    screenModeLabel: string;
    screenModes: Record<"off" | "manual" | "auto", string>;
    screenScopeLabel: string;
    screenScopes: Record<"active_window" | "display", string>;
    screenResLabel: string;
    screenExcludedLabel: string;
    screenExcludedPlaceholder: string;
    screenExcludedRemove: (app: string) => string;
    screenExcludedHint: string;
    screenDiskBudgetLabel: string;
    screenRetentionLabel: string;
    screenOcrLabel: string;
    screenOcrHint: string;
    screenAutoLinkAiLabel: string;
    screenAutoLinkAiHint: string;
    generalHeading: string;
    uiLanguageLabel: string;
    shortcutsHeading: string;
    shortcutsGlobalHeading: string;
    shortcutsAppHeading: string;
    shortcutsMediaHeading: string;
    shortcutsScreenOffTag: string;
    shortcutActions: {
      recordToggle: string;
      quickSnap: string;
      quickAnnotate: string;
      pauseScreen: string;
      searchCalls: string;
      searchTranscript: string;
      copyTranscript: string;
      openSettings: string;
      playPause: string;
      seekAudio: string;
      undoMarkup: string;
      redoMarkup: string;
    };
    setupWizardHeading: string;
    setupWizardDesc: string;
    updatesHeading: string;
    updatesDesc: string;
    autoCheckUpdatesLabel: string;
    autoCheckUpdatesHint: string;
    autoInstallUpdatesLabel: string;
    autoInstallUpdatesHint: string;
    versionLabel: (v: string) => string;
    checkUpdatesBtn: string;
    checkingUpdates: string;
    upToDate: (v: string) => string;
    updateAvailable: (v: string) => string;
    openReleaseBtn: string;
    installUpdateBtn: string;
    installingUpdate: string;
    restartingForUpdate: string;
    updateBusyHint: string;
    envHeading: string;
    envDesc: string;
    envAllGood: string;
    diagnosticsHeading: string;
    diagnosticsDesc: string;
  };
  graph: {
    screenLabel: string;
    title: string;
    subtitle: string;
    searchPlaceholder: string;
    clearSearch: string;
    allKinds: string;
    entityKindLabels: Record<EntityKind, string>;
    statsSummary: (calls: number, entities: number, links: number) => string;
    emptyTitle: string;
    emptyCopy: string;
    noMatchesTitle: string;
    noMatchesCopy: string;
    zoomIn: string;
    zoomOut: string;
    resetView: string;
    closeInspector: string;
    inspectorEmptyTag: string;
    inspectorEmptyTitle: string;
    inspectorEmptyCopy: string;
    topEntitiesHeading: string;
    topLinksHeading: string;
    entityChronicleHeading: string;
    mentionsCount: (n: number) => string;
    conversationHeading: string;
    openRecording: string;
    relatedCallsHeading: string;
    entitiesInCallHeading: string;
    noSummaryYet: string;
    reasonSharedEntities: string;
    reasonSemantic: string;
    hideUnanalyzed: string;
    analyzeFromGraph: string;
    analyzingFromGraph: string;
    batchAnalyzeBtn: (count: number) => string;
    batchProgressText: (completed: number, total: number, title?: string | null) => string;
    batchCancelBtn: string;
  };
  ask: {
    screenLabel: string;
    title: string;
    subtitle: string;
    scopeAll: (count: number) => string;
    scopeCurrent: (title: string) => string;
    newChat: string;
    close: string;
    placeholder: string;
    send: string;
    thinking: string;
    citationsHeading: string;
    setupAiPrompt: string;
    setupAiBtn: string;
    modelMenuLabel: string;
    modelMenuLoading: string;
    modelMenuUnconfigured: string;
    modelOpenSettings: string;
    emptyTitle: string;
    emptySuggestions: [string, string, string];
  };
}

const RU: UiStrings = {
  booting: "Запуск Voxi",
  bootingSubtitle: "Локальное хранилище и whisper.cpp",
  defaultError: "Произошла ошибка.",
  closeToast: "Закрыть уведомление",
  notices: {
    settingsSaved: "Настройки сохранены",
    modelDownloaded: "Модель загружена и активирована",
    engineInstalled: "Движок whisper.cpp установлен",
    sherpaInstalled: "Движок sherpa-onnx установлен",
    storageCleaned: "Выбранные файлы удалены",
    diagnosticsCopied: "Диагностический отчёт скопирован",
    analysisCopied: "Разбор скопирован",
    fullNoteCopied: "Разбор и транскрипт скопированы",
    screenshotSaved: "Скриншот сохранён",
    annotationsSaved: "Аннотации сохранены",
    screenshotCopied: "Скриншот скопирован в буфер обмена",
    autoUpdating: (v) => `Автообновление до Voxi v${v}…`,
  },
  sidebar: {
    sidebarLabel: "Библиотека записей",
    recordingsLabel: "Записи",
    viewRecordings: "Записи",
    viewGraph: "Граф",
    askVoxi: "Спроси Voxi",
    asrMenuLabel: "Выбор модели распознавания",
    asrMenuEmpty: "Нет загруженных моделей",
    asrOpenSettings: "Настройки речи и моделей…",
    renameInputLabel: (title) => `Название записи ${title}`,
    settingsTooltip: "Настройки Whisper",
    deletePrompt: "Удалить запись?",
    deleteBtn: "Удалить",
    cancelBtn: "Отмена",
    renameBtn: "Переименовать",
    newRecording: "Новая запись",
    settings: "Настройки",
    updateBadge: (v) => `Обновление v${v}`,
    searchPlaceholder: "Поиск по записям…",
    clearSearch: "Очистить поиск",
    noSearchMatches: "Записи не найдены",
    aiAnalyzedBadge: "Есть ИИ-разбор",
    analyzeAction: "Разобрать с ИИ",
    copyTranscriptAction: "Копировать транскрипт",
    revealFolderAction: "Показать в папке",
    statusAnalyzing: "Идёт ИИ-разбор",
    statusError: "Ошибка обработки",
    statusUntranscribed: "Без расшифровки",
  },
  ready: {
    screenLabel: "Готов к записи",
    subtitle: "Локальная запись микрофона и системного звука с расшифровкой на вашем ПК.",
    setupHintPrefix: "Запись работает сразу, а для расшифровки речи ",
    setupHintLink: "настройте локальный Whisper",
    startRecording: "Начать запись",
    settings: "Настройки",
    setupWizard: "Мастер установки",
    activeMicLabel: (name) => `Микрофон: ${name}`,
  },
  onboarding: {
    screenLabel: "Мастер установки Voxi",
    skip: "Пропустить",
    back: "← Назад",
    next: "Далее →",
    finish: "Перейти в Voxi",
    startFirstRecording: "Начать первую запись",
    steps: [
      "01 · Знакомство",
      "02 · Окружение",
      "03 · Модель",
      "04 · Готово",
    ],
    welcomeTag: "01 / ЗНАКОМСТВО",
    welcomeTitle: "Локальный рекордер созвонов без облака",
    welcomeCopy:
      "Voxi раздельно записывает ваш микрофон и системный звук в две дорожки FLAC и расшифровывает речь локально через whisper.cpp.",
    featureDualTrackTitle: "Две дорожки (Вы / Собеседник)",
    featureDualTrackDesc: "Чёткое разделение спикеров на уровне аудио без тяжёлой диаризации.",
    featureLocalTitle: "100% локально и приватно",
    featureLocalDesc: "Записи, транскрипты и модели хранятся только на вашем устройстве.",
    languageLabel: "Язык интерфейса",
    envTag: "02 / ПРОВЕРКА ОКРУЖЕНИЯ",
    envTitle: "Права доступа и движок Whisper",
    envCopy:
      "Проверяем доступ к микрофону, системному звуку и наличие локального сервера распознавания.",
    engineReadyLabel: (path, binaryName = "whisper-server") =>
      `${binaryName} найден${path ? `: ${path}` : ""}`,
    engineMissingLabel: "whisper-server пока не найден",
    macInstallHint: "На macOS с Apple Silicon установите через Homebrew: brew install whisper-cpp",
    micPermissionBtn: "Доступ к микрофону",
    screenPermissionBtn: "Запись экрана и звука",
    recheckBtn: "Проверить снова",
    envAllGood: "Окружение готово — критических проблем не найдено.",
    modelTag: "03 / МОДЕЛЬ WHISPER",
    modelTitle: "Выберите и загрузите модель",
    modelCopy:
      "Модель скачивается один раз и проверяется по SHA-256. Для Apple Metal или CUDA рекомендуем Large v3 Turbo.",
    doneTag: "04 / ГОТОВО К РАБОТЕ",
    doneTitle: "Voxi настроен и готов к созвонам",
    doneCopy:
      "Вы можете начать запись прямо сейчас или перейти на главный экран — мастер всегда доступен в настройках.",
    doneEngineLabel: "Движок",
    doneModelLabel: "Активная модель",
    doneModeLabel: "Режим расшифровки",
    doneNeedsSetup: "Требуется настройка Whisper (запись аудио уже работает)",
  },
  recording: {
    screenLabel: "Идёт запись",
    status: "Запись",
    liveSuffix: "· Live Whisper",
    liveSuffixGigaAm: "· Live GigaAM",
    microphone: "Микрофон",
    systemAudio: "Системный звук",
    active: "слышит",
    silent: "тишина",
    silenceWarningMic:
      "Микрофон молчит уже 20 сек — проверьте mute гарнитуры или доступ в Системных настройках.",
    silenceWarningSys:
      "Системный звук молчит уже 25 сек — проверьте разрешение «Запись экрана» или вывод звука.",
    silenceWarningBoth:
      "Обе дорожки молчат более 25 сек — проверьте микрофон и источник звука.",
    checkPermissions: "Проверить права",
    dismissWarning: "Скрыть",
    liveFeedLabel: "Живая расшифровка",
    liveFeedTitle: "Live-расшифровка",
    liveFeedEmpty: "Речь распознаётся автоматически во время пауз…",
    stop: "Остановить",
    screenActive: "Аудио + Экран",
    screenPaused: "Экран на паузе",
    screenExcluded: "Скрытое окно",
    screenCount: (count) => `Кадров: ${count}`,
    snapBtn: "Скриншот",
    annotateBtn: "Пометить",
    pauseScreenBtn: "Пауза экрана",
    resumeScreenBtn: "Возобновить экран",
  },
  processing: {
    screenLabel: "Обработка записи",
    localWhisper: "Локальный Whisper",
    localGigaAm: "Локальный GigaAM v3",
    segmentProgress: (done, total) => `Фрагмент ${done} из ${total}`,
  },
  failure: {
    screenLabel: "Ошибка",
    label: "Ошибка",
    newRecording: "Новая запись",
    settings: "Настройки",
  },
  transcript: {
    screenLabel: "Расшифровка",
    titlePlaceholder: "Название записи",
    saveTitleLabel: "Сохранить название",
    toolbarLabel: "Действия с диалогом",
    transcribe: "Расшифровать",
    reTranscribe: "Перетранскрибировать",
    reTranscribeTooltipReady: "Распознать текущей моделью Whisper",
    reTranscribeTooltipSetup: "Настроить Whisper для расшифровки",
    copyLabel: "Скопировать диалог",
    copyTitle: "Скопировать Markdown",
    copied: "Скопировано",
    openFolder: "Открыть папку записи",
    searchPlaceholder: "Поиск по расшифровке…",
    searchCount: (shown, total) => `${shown} из ${total}`,
    clearSearch: "Очистить поиск",
    emptyRecorded:
      "Аудиодорожки сохранены локально. Настройте Whisper и нажмите «Расшифровать».",
    emptyNoSpeech: "Речь не обнаружена или расшифровка ещё не выполнялась.",
    transcribeNow: "Расшифровать сейчас",
    setupWhisper: "Настроить Whisper",
    noSearchResults: (q) => `Ничего не найдено по запросу «${q}».`,
    copyPathLabel: "Скопировать путь",
    copyPathTitle: "Скопировать путь",
    copyPathMenuLabel: "Какой путь скопировать",
    copyPathChoices: {
      markdown: "Путь к transcript.md",
      json: "Путь к transcript.json",
      analysis_md: "Путь к analysis.md",
      analysis_json: "Путь к analysis.json",
      microphone: "Путь к microphone.flac",
      system: "Путь к system.flac",
      folder: "Путь к папке записи",
    },
    tabTranscript: "Транскрипт",
    tabAnalysis: "Разбор ИИ",
    tabVisuals: "Экран",
    visualsEmpty: "Скриншотов пока нет",
    visualsEmptyHint: "Включите захват экрана или нажмите ⌘⇧9 во время записи.",
    visualsConfigureBtn: "Настроить экран",
    visualsPromote: "Закрепить",
    visualsDismiss: "Скрыть",
    visualsPinned: "Закреплён",
    visualsAuto: "Авто",
    visualsManual: "Вручную",
    visualsInlineToggle: "В тексте",
    visualsAnnotationsCount: (n) => `Пометок: ${n}`,
    filmstripTitle: (n) => `Лента экрана (${n})`,
    filmstripEmpty: "Дополнительных кадров ленты нет.",
    annotatorTitle: "Разметка скриншота",
    annotatorToolSelect: "Выбор",
    annotatorToolArrow: "Стрелка",
    annotatorToolRect: "Рамка",
    annotatorToolPen: "Перо",
    annotatorToolHighlight: "Маркер",
    annotatorToolText: "Текст",
    annotatorToolRedactPixel: "Пиксели",
    annotatorToolRedactSolid: "Замазать",
    annotatorUndo: "Отменить",
    annotatorRedo: "Повторить",
    annotatorDelete: "Удалить выбранное",
    annotatorCaptionPlaceholder: "Подпись или заметка к кадру…",
    annotatorTextPrompt: "Введите текст пометки:",
    annotatorJumpAudio: "К моменту в аудио",
    annotatorCopyImage: "Копировать PNG",
    annotatorDescribeAi: "Описать с ИИ",
    annotatorDescribingAi: "Анализ кадра…",
    annotatorSave: "Сохранить",
    annotatorSaveClose: "Сохранить и закрыть",
    annotatorClose: "Закрыть",
    annotatorQuickHint: "Enter — сохранить и закрыть · Esc — закрыть без правок",
    annotatorPrev: "Предыдущий кадр",
    annotatorNext: "Следующий кадр",
    annotatorZoomIn: "Приблизить",
    annotatorZoomOut: "Отдалить",
    annotatorZoomReset: "Сбросить масштаб",
    annotatorZoomSlider: "Масштаб",
    annotatorFilmstripLabel: "Слайдер кадров",
    analyzeBtn: "Разобрать с ИИ",
    reAnalyzeBtn: "Обновить разбор",
    analysisPresetLabel: "Фокус разбора",
    analysisPresets: {
      auto: "Авто (универсальный)",
      daily: "Дейли / стендап",
      one_on_one: "1-на-1 / ревью",
      client: "Клиент / продажи",
      interview: "Интервью / наём",
    },
    renameSpeakerHint: "Нажмите на имя спикера, чтобы переименовать во всей записи",
    renameSpeakerSave: "Сохранить имя",
    renameSpeakerCancel: "Отмена",
    analyzeTooltipReady: "Сформировать выжимку и задачи через ИИ",
    analyzeTooltipSetup: "Настроить локальный или облачный ИИ",
    analyzingTitle: "ИИ анализирует разговор…",
    analyzingCopy:
      "Длинные звонки обрабатываются частями (map-reduce), чтобы уверенно работать даже на слабых ПК.",
    analysisStagePart: (stage) =>
      stage === "merge"
        ? "Финальная сборка разбора…"
        : `Обработка фрагмента ${stage}…`,
    cancelAnalyzeBtn: "Остановить разбор",
    followPlayback: "Следовать",
    copyTurn: "Копировать реплику",
    copyActionsBtn: "Копировать задачи",
    actionsCopied: "Задачи скопированы",
    analysisEmptyCopy:
      "Один компактный проход: осмысленный заголовок, суть встречи, опорные точки с таймкодами, задачи и ключевые сущности.",
    analysisEmptyAction: "Разобрать сейчас",
    analysisSetupAction: "Настроить ИИ",
    analysisCopyBtn: "Копировать разбор",
    copyAllBtn: "Копировать всё",
    aiModelLabel: "Модель ИИ",
    analysisApplyTitle: "Применить заголовок",
    analysisModelLabel: "Модель",
    analysisSummaryHeading: "Краткое саммари",
    analysisKeyPointsHeading: "Опорные точки",
    analysisJumpHint: "Нажмите на таймкод, чтобы перейти к реплике",
    analysisActionsHeading: "Договорённости и задачи",
    analysisNoActions: "Явных поручений не выделено.",
    analysisEntitiesHeading: "Проекты, люди и темы",
    relatedCallsHeading: "Связанные звонки",
    openRelatedCall: "Открыть",
    jumpPlayTurn: "Слушать с этого момента",
    playerLabel: "Аудиоплеер записи",
    play: "Воспроизвести",
    pause: "Пауза",
    trackYou: "You",
    trackOther: "Other",
    muteTrack: (label) => `Выключить дорожку ${label}`,
    unmuteTrack: (label) => `Включить дорожку ${label}`,
    speedLabel: "Скорость воспроизведения",
    audioUnavailable: "Аудиофайл недоступен",
    entityKinds: {
      project: "Проект",
      person: "Человек",
      company: "Компания",
      topic: "Тема",
    },
    exportObsidian: "В Obsidian",
    obsidianExported: (path) => `Экспортировано в ${path}`,
    askAboutCall: "Спросить по звонку",
    speakerFilterAll: "Все",
    speakerFilterLabel: "Фильтр по спикеру",
  },
  settings: {
    dialogLabel: "Настройки Voxi",
    title: "Настройки",
    closeLabel: "Закрыть настройки",
    closeTitle: "Закрыть (Esc)",
    downloading: (item) => `Загрузка: ${item}`,
    cancelDownload: "Отменить загрузку",
    asrEngineLabel: "Движок распознавания",
    asrEngines: {
      whisper: "Whisper (RU + EN)",
      giga_am: "Сбер GigaAM v3 (RU)",
    },
    asrEngineHints: {
      whisper: "Универсальный мультиязычный движок (RU, EN и 90+ языков, ускорение Metal / CUDA).",
      giga_am: "Модель Сбера с лучшим качеством русской речи и автоматической пунктуацией.",
    },
    engineHeading: "Движок whisper.cpp",
    gigaAmHeading: "Движок sherpa-onnx (GigaAM v3)",
    engineStatusReady: "Готов к работе",
    engineStatusMissing: "Не найден",
    engineBinaryLabel: "Активный бинарник",
    engineMissingHint:
      "Установите whisper.cpp (на macOS: brew install whisper-cpp) или укажите путь к whisper-server ниже.",
    gigaAmMissingHint:
      "Движок sherpa-onnx не найден. Нажмите «Скачать» — Voxi загрузит и проверит архив автоматически.",
    downloadCpu: "Скачать whisper.cpp CPU (9 МБ)",
    downloadCuda: "Скачать whisper.cpp NVIDIA CUDA (685 МБ)",
    downloadSherpa: (sizeMb) => `Скачать sherpa-onnx (${sizeMb} МБ)`,
    customPathLabel: "Свой путь к whisper-server (опционально)",
    customSherpaPathLabel: "Свой путь к sherpa-onnx-offline (опционально)",
    customPathPlaceholderAuto: "Оставьте пустым для автопоиска",
    modelHeading: "Модель распознавания",
    paramsHeading: "Параметры распознавания",
    modelMb: "МБ",
    modelSummary: {
      base: "Быстрая, работает на любом CPU",
      small: "Баланс скорости и точности",
      large_v3_turbo: "Быстрая мультиязычная (Metal / NVIDIA CUDA)",
      podlodka_turbo_ru: "Русский файн-тюн Whisper Large v3 Turbo (минимум искажений)",
      large_v3: "Полная Whisper Large v3 (максимальный запас)",
      giga_am_v3_e2e_rnnt: "Сбер E2E RNN-T с пунктуацией (лучшая точность для RU)",
      giga_am_v3_e2e_ctc: "Сбер E2E CTC с пунктуацией (быстрая для RU на CPU)",
    },
    activeBadge: "Активна",
    selectBtn: "Выбрать",
    downloadBtn: "Скачать",
    downloadingInline: "Загрузка…",
    modeLabel: "Режим транскрибации",
    modeLive: "Live (1–2 с после стопа)",
    modePostCall: "После звонка (минимум нагрузки)",
    languageLabel: "Язык речи",
    gigaAmLanguageNote: "Русский (GigaAM v3)",
    autoDetect: "Автоопределение",
    backendLabel: "Ускорение (Backend)",
    backendAutoMac: "Авто (Metal GPU)",
    backendAutoOther: "Авто (GPU если доступен)",
    backendMetal: "Apple Metal",
    backendCuda: "NVIDIA CUDA",
    backendCpu: "Только CPU",
    vocabLabel: "Словарь терминов (через запятую)",
    aiHeading: "ИИ-разбор разговора",
    aiProviderLabel: "Провайдер ИИ",
    aiProviders: {
      disabled: "Выключен",
      local: "Локальный сервер",
      cloud: "Облачный API",
    },
    aiPresetsLabel: "Быстрый выбор",
    aiBaseUrlLabel: "Base URL",
    aiModelLabel: "Модель ИИ",
    aiModelSearchPlaceholder: "Поиск модели…",
    aiModelCustomOption: "Указать модель вручную…",
    aiModelCustomLabel: "ID модели вручную",
    aiFetchModelsTitle: "Загрузить список моделей от провайдера",
    localDetectedBadge: "Сервер запущен",
    aiRecentPrefix: "Недавняя",
    aiAutoPickedNotice: (model) => `Автовыбрана доступная модель: ${model}`,
    aiApiKeyLabel: "API-ключ",
    aiApiKeyPlaceholder: "sk-… (опционально для локальных серверов)",
    aiApiKeyOptionalToggle: "Указать API-ключ (опционально)",
    aiAutoAnalyzeLabel: "Авто-разбор после расшифровки",
    aiAutoAnalyzeHint: "Если сервер недоступен, транскрипт всё равно сохранится без ошибок.",
    aiAutoTitleLabel: "Авто-заголовок после расшифровки",
    aiAutoTitleHint: "Генерирует короткое название звонка по транскрипту без полного разбора ИИ.",
    aiTestBtn: "Проверить подключение",
    aiTesting: "Проверка…",
    aiPresetLabel: "Фокус разбора по умолчанию",
    aiPresets: {
      auto: "Авто (универсальный)",
      daily: "Дейли / стендап",
      one_on_one: "1-на-1 / ревью",
      client: "Клиент / продажи",
      interview: "Интервью / наём",
    },
    llamaHeading: "Встроенный движок llama.cpp",
    llamaStatusRunning: "Запущен локально",
    llamaStatusReady: "Бинарник найден",
    llamaStatusMissing: "Бинарник llama-server не найден",
    llamaBinaryLabel: "Активный бинарник",
    llamaMissingHint:
      "Установите llama.cpp (на macOS: brew install llama.cpp), чтобы запускать локальные GGUF-модели в один клик.",
    llamaActiveModelLabel: "Управляемая GGUF-модель",
    llamaSelectModelPlaceholder: "Выберите установленную модель…",
    llamaCustomGgufLabel: "Свой путь к файлу .gguf (опционально)",
    llamaCustomGgufPlaceholder: "/Users/.../model.gguf",
    llamaStartBtn: "Запустить llama-server",
    llamaStopBtn: "Остановить",
    llamaCatalogHeading: "Скачать GGUF-модель (HuggingFace)",
    llamaDownloadBtn: (sizeMb) => `Скачать (${sizeMb} МБ)`,
    llamaDownloadedTag: "На диске",
    globalShortcutLabel: "Глобальные клавиши",
    globalShortcutHint: "Работают поверх любых окон и в системном трее.",
    cleanupOpenBtn: "Очистить",
    cleanupSystemHeading: "Хранилище и очистка",
    cleanupSystemDesc: "Выборочное удаление скачанных моделей, локальных движков и временного кэша.",
    cleanupSystemBtn: "Очистить",
    cleanupTitle: "Очистка моделей и движков",
    cleanupDesc: "Отметьте элементы, которые хотите удалить с диска. Записи и транскрипты не затрагиваются.",
    cleanupLoading: "Подсчёт размера…",
    cleanupEmpty: "На диске нет загруженных моделей, локальных движков или временного кэша.",
    cleanupSelectUnused: "Выбрать неактивные",
    cleanupDeleteBtn: (sizeText) => `Удалить (${sizeText})`,
    cleanupConfirmTitle: (count, sizeText) =>
      `Удалить выбранные элементы (${count}, ${sizeText})? При необходимости их можно будет скачать снова.`,
    cleanupConfirmCancel: "Назад",
    cleanupConfirmApply: "Удалить",
    cleanupActiveTag: "Активна",
    cleanupKinds: {
      model: "Модель",
      engine: "Движок",
      cache: "Кэш",
    },
    githubTitle: "Репозиторий проекта Voxi на GitHub",
    checkEnv: "Проверить окружение",
    diagnostics: "Скопировать диагностику",
    diagnosticsTitle: "Скопировать отчёт диагностики в буфер обмена",
    setupWizard: "Запустить мастер",
    save: "Сохранить",
    cancel: "Отмена",
    navLabel: "Категории настроек",
    categories: {
      speech: "Распознавание",
      screen: "Экран",
      ai: "ИИ-разбор",
      shortcuts: "Клавиши",
      general: "Интерфейс",
      system: "Система",
    },
    screenHeading: "Захват экрана",
    screenDesc: "Снимки ключевых кадров во время созвона и отбор после расшифровки.",
    screenPrivacyHeading: "Приватность и кэш",
    screenModeLabel: "Режим",
    screenModes: {
      off: "Выкл",
      manual: "Вручную",
      auto: "Авто",
    },
    screenScopeLabel: "Область",
    screenScopes: {
      active_window: "Активное окно",
      display: "Весь экран",
    },
    screenResLabel: "Разрешение",
    screenExcludedLabel: "Исключённые приложения",
    screenExcludedPlaceholder: "Добавить приложение…",
    screenExcludedRemove: (app) => `Убрать ${app}`,
    screenExcludedHint: "Скрытые окна не попадают в кадры и ленту.",
    screenDiskBudgetLabel: "Кэш ленты, МБ",
    screenRetentionLabel: "Хранить, дней",
    screenOcrLabel: "Локальный OCR",
    screenOcrHint: "Поиск по тексту на слайдах",
    screenAutoLinkAiLabel: "Контекст экрана в ИИ",
    screenAutoLinkAiHint: "Передавать текст слайдов в саммари",
    generalHeading: "Язык и внешний вид",
    uiLanguageLabel: "Язык интерфейса",
    shortcutsHeading: "Горячие клавиши",
    shortcutsGlobalHeading: "Глобальные",
    shortcutsAppHeading: "Навигация",
    shortcutsMediaHeading: "Плеер и разметка",
    shortcutsScreenOffTag: "Экран выкл",
    shortcutActions: {
      recordToggle: "Начать / остановить запись",
      quickSnap: "Быстрый скриншот",
      quickAnnotate: "Скриншот и пометка (HUD)",
      pauseScreen: "Пауза захвата экрана",
      searchCalls: "Поиск по записям",
      searchTranscript: "Поиск в транскрипте",
      copyTranscript: "Скопировать транскрипт",
      openSettings: "Настройки",
      playPause: "Воспроизведение / пауза",
      seekAudio: "Перемотка ±5 сек",
      undoMarkup: "Отменить пометку",
      redoMarkup: "Повторить пометку",
    },
    setupWizardHeading: "Первоначальная настройка",
    setupWizardDesc: "Пошаговая проверка прав доступа, движка Whisper и загрузки модели.",
    updatesHeading: "Обновления Voxi",
    updatesDesc: "Проверка и установка новых релизов с GitHub.",
    autoCheckUpdatesLabel: "Проверять обновления автоматически",
    autoCheckUpdatesHint: "При запуске и каждые 6 часов в фоне",
    autoInstallUpdatesLabel: "Автообновление",
    autoInstallUpdatesHint: "Скачивать и устанавливать обновления, когда запись не идёт",
    versionLabel: (v) => `Версия ${v}`,
    checkUpdatesBtn: "Проверить обновления",
    checkingUpdates: "Проверка…",
    upToDate: (v) => `Установлена актуальная версия v${v}`,
    updateAvailable: (v) => `Доступна новая версия v${v}`,
    openReleaseBtn: "Релиз",
    installUpdateBtn: "Обновить и перезапустить",
    installingUpdate: "Скачивание и установка…",
    restartingForUpdate: "Перезапуск Voxi для завершения обновления…",
    updateBusyHint: "Остановите запись или дождитесь расшифровки перед обновлением.",
    envHeading: "Проверка окружения",
    envDesc: "Доступность микрофона, захвата системного звука и локального whisper-server.",
    envAllGood: "Все компоненты окружения в порядке.",
    diagnosticsHeading: "Диагностический отчёт",
    diagnosticsDesc: "Копирует обезличенную сводку о системе и ошибках в буфер обмена.",
  },
  graph: {
    screenLabel: "Граф разговоров",
    title: "Граф знаний и памяти",
    subtitle: "Связи между созвонами, проектами, людьми и темами",
    searchPlaceholder: "Поиск по графу…",
    clearSearch: "Сбросить поиск",
    allKinds: "Все",
    entityKindLabels: {
      project: "Проекты",
      person: "Люди",
      company: "Компании",
      topic: "Темы",
    },
    statsSummary: (calls, entities, links) =>
      `${calls} созвонов · ${entities} сущностей · ${links} связей`,
    emptyTitle: "Граф пока пуст",
    emptyCopy:
      "Запишите или проанализируйте несколько созвонов, чтобы Voxi собрал карту проектов, людей и тем.",
    noMatchesTitle: "Ничего не найдено",
    noMatchesCopy: "Попробуйте другой запрос или снимите фильтр по категории.",
    zoomIn: "Приблизить",
    zoomOut: "Отдалить",
    resetView: "Сбросить масштаб",
    closeInspector: "Закрыть карточку",
    inspectorEmptyTag: "ПАМЯТЬ ВОКСИ",
    inspectorEmptyTitle: "Выберите узел на графе",
    inspectorEmptyCopy:
      "Нажмите на сущность, чтобы увидеть хронику упоминаний во всех созвонах, или выберите созвон для перехода к записи.",
    topEntitiesHeading: "Ключевые сущности",
    topLinksHeading: "Связанные созвоны",
    entityChronicleHeading: "Хроника по созвонам",
    mentionsCount: (n) => `${n} упом.`,
    conversationHeading: "Созвон в графе",
    openRecording: "Открыть запись",
    relatedCallsHeading: "Связанные звонки",
    entitiesInCallHeading: "Упомянутые сущности",
    noSummaryYet: "ИИ-разбор для этой записи ещё не запускался.",
    reasonSharedEntities: "Общие темы и сущности",
    reasonSemantic: "Смысловая связь (ИИ)",
    hideUnanalyzed: "Скрыть неразобранные",
    analyzeFromGraph: "Разобрать с ИИ",
    analyzingFromGraph: "Анализ…",
    batchAnalyzeBtn: (count) => `Разобрать все (${count})`,
    batchProgressText: (completed, total, title) =>
      title ? `ИИ-разбор: ${completed} из ${total} · ${title}` : `ИИ-разбор: ${completed} из ${total}`,
    batchCancelBtn: "Остановить",
  },
  ask: {
    screenLabel: "Спроси Voxi",
    title: "Спроси Voxi",
    subtitle: "Вопросы по одному созвону или всей базе со ссылками на точные моменты [MM:SS]",
    scopeAll: (count) => `Все записи (${count})`,
    scopeCurrent: (title) => `Текущий: ${title}`,
    newChat: "Новый чат",
    close: "Закрыть",
    placeholder: "Что обсуждали про архитектуру, дедлайны или задачи?..",
    send: "Спросить",
    thinking: "Ищу ответ в созвонах…",
    citationsHeading: "Источники по таймкодам",
    setupAiPrompt: "Подключите локальный или облачный ИИ в настройках, чтобы задавать вопросы по звонкам.",
    setupAiBtn: "Настроить ИИ",
    modelMenuLabel: "Выбор модели ИИ",
    modelMenuLoading: "Обновление списка…",
    modelMenuUnconfigured: "ИИ-провайдер не подключён",
    modelOpenSettings: "Настройки ИИ…",
    emptyTitle: "Спросите что угодно о ваших созвонах",
    emptySuggestions: [
      "Какие ключевые решения приняли на последних созвонах?",
      "Какие открытые задачи и дедлайны упоминались?",
      "О чём договорились по архитектуре и следующим шагам?",
    ],
  },
};

const EN: UiStrings = {
  booting: "Starting Voxi",
  bootingSubtitle: "Local store and whisper.cpp",
  defaultError: "Something went wrong.",
  closeToast: "Dismiss notification",
  notices: {
    settingsSaved: "Settings saved",
    modelDownloaded: "Model downloaded and activated",
    engineInstalled: "whisper.cpp engine installed",
    sherpaInstalled: "sherpa-onnx engine installed",
    storageCleaned: "Selected files deleted",
    diagnosticsCopied: "Diagnostics report copied",
    analysisCopied: "Summary copied",
    fullNoteCopied: "Analysis and transcript copied",
    screenshotSaved: "Screenshot saved",
    annotationsSaved: "Annotations saved",
    screenshotCopied: "Screenshot copied to clipboard",
    autoUpdating: (v) => `Auto-updating Voxi to v${v}…`,
  },
  sidebar: {
    sidebarLabel: "Recordings library",
    recordingsLabel: "Recordings",
    viewRecordings: "Calls",
    viewGraph: "Graph",
    askVoxi: "Ask Voxi",
    asrMenuLabel: "Select speech model",
    asrMenuEmpty: "No models installed yet",
    asrOpenSettings: "Speech & model settings…",
    renameInputLabel: (title) => `Recording title ${title}`,
    settingsTooltip: "Whisper Settings",
    deletePrompt: "Delete recording?",
    deleteBtn: "Delete",
    cancelBtn: "Cancel",
    renameBtn: "Rename",
    newRecording: "New Recording",
    settings: "Settings",
    updateBadge: (v) => `Update v${v}`,
    searchPlaceholder: "Filter calls…",
    clearSearch: "Clear filter",
    noSearchMatches: "No matching calls",
    aiAnalyzedBadge: "AI summary ready",
    analyzeAction: "Analyze with AI",
    copyTranscriptAction: "Copy transcript",
    revealFolderAction: "Reveal folder",
    statusAnalyzing: "AI analysis running",
    statusError: "Processing error",
    statusUntranscribed: "Not transcribed yet",
  },
  ready: {
    screenLabel: "Ready to record",
    subtitle:
      "Record your microphone and system audio locally with on-device transcription.",
    setupHintPrefix: "Recording works out of the box. For transcription, ",
    setupHintLink: "configure local Whisper",
    startRecording: "Start Recording",
    settings: "Settings",
    setupWizard: "Setup Wizard",
    activeMicLabel: (name) => `Mic: ${name}`,
  },
  onboarding: {
    screenLabel: "Voxi Setup Wizard",
    skip: "Skip",
    back: "← Back",
    next: "Next →",
    finish: "Open Voxi",
    startFirstRecording: "Start First Recording",
    steps: [
      "01 · Welcome",
      "02 · Environment",
      "03 · Model",
      "04 · Ready",
    ],
    welcomeTag: "01 / WELCOME",
    welcomeTitle: "Private dual-track call recorder",
    welcomeCopy:
      "Voxi captures your microphone and system audio into separate FLAC tracks and transcribes speech locally via whisper.cpp.",
    featureDualTrackTitle: "Dual tracks (You / Other)",
    featureDualTrackDesc: "Clean speaker separation straight from audio routing without heavy diarization.",
    featureLocalTitle: "100% local & private",
    featureLocalDesc: "Recordings, transcripts, and models stay strictly on your machine.",
    languageLabel: "Interface language",
    envTag: "02 / ENVIRONMENT CHECK",
    envTitle: "Permissions & Whisper engine",
    envCopy:
      "Verify microphone access, system audio capture, and local speech engine availability.",
    engineReadyLabel: (path, binaryName = "whisper-server") =>
      `${binaryName} detected${path ? `: ${path}` : ""}`,
    engineMissingLabel: "whisper-server not detected yet",
    macInstallHint: "On Apple Silicon macOS, install via Homebrew: brew install whisper-cpp",
    micPermissionBtn: "Microphone Access",
    screenPermissionBtn: "Screen & System Audio",
    recheckBtn: "Re-check",
    envAllGood: "Environment looks good — no issues detected.",
    modelTag: "03 / WHISPER MODEL",
    modelTitle: "Choose & download a model",
    modelCopy:
      "Downloaded once with SHA-256 verification. Large v3 Turbo is recommended for Apple Metal or CUDA.",
    doneTag: "04 / ALL SET",
    doneTitle: "Voxi is ready for your calls",
    doneCopy:
      "Start a recording right away or head to the main screen — you can reopen this wizard anytime.",
    doneEngineLabel: "Engine",
    doneModelLabel: "Active model",
    doneModeLabel: "Transcription mode",
    doneNeedsSetup: "Whisper setup pending (audio recording already works)",
  },
  recording: {
    screenLabel: "Recording in progress",
    status: "Recording",
    liveSuffix: "· Live Whisper",
    liveSuffixGigaAm: "· Live GigaAM",
    microphone: "Microphone",
    systemAudio: "System Audio",
    active: "active",
    silent: "silent",
    silenceWarningMic:
      "Microphone has been silent for 20s — check headset mute or microphone permissions.",
    silenceWarningSys:
      "System audio has been silent for 25s — check Screen Recording permission or audio output.",
    silenceWarningBoth:
      "Both audio tracks have been silent for 25s — check your mic and output device.",
    checkPermissions: "Check permissions",
    dismissWarning: "Dismiss",
    liveFeedLabel: "Live transcript",
    liveFeedTitle: "Live Transcript",
    liveFeedEmpty: "Speech is transcribed automatically during pauses…",
    stop: "Stop",
    screenActive: "Audio + Screen",
    screenPaused: "Screen paused",
    screenExcluded: "Excluded app",
    screenCount: (count) => `Frames: ${count}`,
    snapBtn: "Snap",
    annotateBtn: "Annotate",
    pauseScreenBtn: "Pause screen",
    resumeScreenBtn: "Resume screen",
  },
  processing: {
    screenLabel: "Processing recording",
    localWhisper: "Local Whisper",
    localGigaAm: "Local GigaAM v3",
    segmentProgress: (done, total) => `Segment ${done} of ${total}`,
  },
  failure: {
    screenLabel: "Error",
    label: "Error",
    newRecording: "New Recording",
    settings: "Settings",
  },
  transcript: {
    screenLabel: "Transcript",
    titlePlaceholder: "Recording title",
    saveTitleLabel: "Save title",
    toolbarLabel: "Transcript actions",
    transcribe: "Transcribe",
    reTranscribe: "Re-transcribe",
    reTranscribeTooltipReady: "Transcribe with the active Whisper model",
    reTranscribeTooltipSetup: "Configure Whisper to transcribe",
    copyLabel: "Copy transcript",
    copyTitle: "Copy Markdown",
    copied: "Copied",
    openFolder: "Open recording folder",
    searchPlaceholder: "Search transcript…",
    searchCount: (shown, total) => `${shown} of ${total}`,
    clearSearch: "Clear search",
    emptyRecorded:
      "Audio tracks are saved locally. Configure Whisper and click Transcribe.",
    emptyNoSpeech: "No speech detected or not transcribed yet.",
    transcribeNow: "Transcribe now",
    setupWhisper: "Setup Whisper",
    noSearchResults: (q) => `No matches for “${q}”.`,
    copyPathLabel: "Copy path",
    copyPathTitle: "Copy path",
    copyPathMenuLabel: "Choose path to copy",
    copyPathChoices: {
      markdown: "Copy transcript.md path",
      json: "Copy transcript.json path",
      analysis_md: "Copy analysis.md path",
      analysis_json: "Copy analysis.json path",
      microphone: "Copy microphone.flac path",
      system: "Copy system.flac path",
      folder: "Copy folder path",
    },
    tabTranscript: "Transcript",
    tabAnalysis: "AI Summary",
    tabVisuals: "Screen",
    visualsEmpty: "No screenshots yet",
    visualsEmptyHint: "Enable Screen Capture or press ⌘⇧9 while recording.",
    visualsConfigureBtn: "Screen Settings",
    visualsPromote: "Pin",
    visualsDismiss: "Dismiss",
    visualsPinned: "Pinned",
    visualsAuto: "Auto",
    visualsManual: "Manual",
    visualsInlineToggle: "Inline",
    visualsAnnotationsCount: (n) => `Marks: ${n}`,
    filmstripTitle: (n) => `Screen Filmstrip (${n})`,
    filmstripEmpty: "No extra filmstrip frames.",
    annotatorTitle: "Screenshot Markup",
    annotatorToolSelect: "Select",
    annotatorToolArrow: "Arrow",
    annotatorToolRect: "Rect",
    annotatorToolPen: "Pen",
    annotatorToolHighlight: "Highlight",
    annotatorToolText: "Text",
    annotatorToolRedactPixel: "Pixelate",
    annotatorToolRedactSolid: "Redact",
    annotatorUndo: "Undo",
    annotatorRedo: "Redo",
    annotatorDelete: "Delete selected",
    annotatorCaptionPlaceholder: "Caption or note for this frame…",
    annotatorTextPrompt: "Enter annotation text:",
    annotatorJumpAudio: "Jump to audio",
    annotatorCopyImage: "Copy image",
    annotatorDescribeAi: "Describe with AI",
    annotatorDescribingAi: "Analyzing frame…",
    annotatorSave: "Save",
    annotatorSaveClose: "Save & Close",
    annotatorClose: "Close",
    annotatorQuickHint: "Enter to save & close · Esc to close",
    annotatorPrev: "Previous frame",
    annotatorNext: "Next frame",
    annotatorZoomIn: "Zoom in",
    annotatorZoomOut: "Zoom out",
    annotatorZoomReset: "Reset zoom",
    annotatorZoomSlider: "Zoom level",
    annotatorFilmstripLabel: "Frame slider",
    analyzeBtn: "Analyze with AI",
    reAnalyzeBtn: "Re-run Analysis",
    analysisPresetLabel: "Analysis focus",
    analysisPresets: {
      auto: "Auto (general)",
      daily: "Daily / Standup",
      one_on_one: "1-on-1 / Check-in",
      client: "Client / Sales",
      interview: "Interview / Hiring",
    },
    renameSpeakerHint: "Click a speaker name to rename across this recording",
    renameSpeakerSave: "Save name",
    renameSpeakerCancel: "Cancel",
    analyzeTooltipReady: "Generate structured summary, key points & tasks",
    analyzeTooltipSetup: "Configure local or cloud AI provider",
    analyzingTitle: "AI is analyzing the conversation…",
    analyzingCopy:
      "Long calls are summarized via map-reduce chunks so lightweight local models stay fast and accurate.",
    analysisStagePart: (stage) =>
      stage === "merge"
        ? "Merging final summary…"
        : `Processing chunk ${stage}…`,
    cancelAnalyzeBtn: "Cancel Analysis",
    followPlayback: "Follow",
    copyTurn: "Copy turn",
    copyActionsBtn: "Copy tasks",
    actionsCopied: "Tasks copied",
    analysisEmptyCopy:
      "Single structured pass: meaningful title, executive summary, clickable timeline key points, action items, and entities.",
    analysisEmptyAction: "Analyze Now",
    analysisSetupAction: "Configure AI",
    analysisCopyBtn: "Copy Summary",
    copyAllBtn: "Copy All",
    aiModelLabel: "AI Model",
    analysisApplyTitle: "Apply Suggested Title",
    analysisModelLabel: "Model",
    analysisSummaryHeading: "Summary",
    analysisKeyPointsHeading: "Key Points",
    analysisJumpHint: "Click any timestamp to jump to that turn",
    analysisActionsHeading: "Action Items",
    analysisNoActions: "No explicit action items detected.",
    analysisEntitiesHeading: "Projects, People & Topics",
    relatedCallsHeading: "Related Calls",
    openRelatedCall: "Open",
    jumpPlayTurn: "Play from this moment",
    playerLabel: "Recording audio player",
    play: "Play",
    pause: "Pause",
    trackYou: "You",
    trackOther: "Other",
    muteTrack: (label) => `Mute ${label} track`,
    unmuteTrack: (label) => `Unmute ${label} track`,
    speedLabel: "Playback speed",
    audioUnavailable: "Audio track unavailable",
    entityKinds: {
      project: "Project",
      person: "Person",
      company: "Company",
      topic: "Topic",
    },
    exportObsidian: "Obsidian",
    obsidianExported: (path) => `Exported to ${path}`,
    askAboutCall: "Ask about call",
    speakerFilterAll: "All",
    speakerFilterLabel: "Filter by speaker",
  },
  settings: {
    dialogLabel: "Voxi Settings",
    title: "Settings",
    closeLabel: "Close settings",
    closeTitle: "Close (Esc)",
    downloading: (item) => `Downloading: ${item}`,
    cancelDownload: "Cancel download",
    asrEngineLabel: "Speech Recognition Engine",
    asrEngines: {
      whisper: "Whisper (RU + EN)",
      giga_am: "Sber GigaAM v3 (RU)",
    },
    asrEngineHints: {
      whisper: "Multilingual engine (90+ languages, Metal / CUDA GPU acceleration).",
      giga_am: "Sber Conformer model with top Russian accuracy and automatic punctuation.",
    },
    engineHeading: "whisper.cpp Engine",
    gigaAmHeading: "sherpa-onnx Engine (GigaAM v3)",
    engineStatusReady: "Ready",
    engineStatusMissing: "Not installed",
    engineBinaryLabel: "Active binary",
    engineMissingHint:
      "Install whisper.cpp (on macOS: brew install whisper-cpp) or specify a custom whisper-server path below.",
    gigaAmMissingHint:
      "sherpa-onnx is not installed yet. Click Download below to fetch and verify it automatically.",
    downloadCpu: "Download whisper.cpp CPU (9 MB)",
    downloadCuda: "Download whisper.cpp NVIDIA CUDA (685 MB)",
    downloadSherpa: (sizeMb) => `Download sherpa-onnx (${sizeMb} MB)`,
    customPathLabel: "Custom whisper-server path (optional)",
    customSherpaPathLabel: "Custom sherpa-onnx-offline path (optional)",
    customPathPlaceholderAuto: "Leave empty for auto-detection",
    modelHeading: "Speech Model",
    paramsHeading: "Transcription Options",
    modelMb: "MB",
    modelSummary: {
      base: "Fastest on any CPU",
      small: "Balanced speed and accuracy",
      large_v3_turbo: "Fast multilingual balance (Metal / NVIDIA CUDA)",
      podlodka_turbo_ru: "Russian fine-tune of Whisper Large v3 Turbo",
      large_v3: "Full Whisper Large v3 for maximum quality",
      giga_am_v3_e2e_rnnt: "Sber E2E RNN-T with punctuation (best RU accuracy)",
      giga_am_v3_e2e_ctc: "Sber E2E CTC with punctuation (fast RU on CPU)",
    },
    activeBadge: "Active",
    selectBtn: "Select",
    downloadBtn: "Download",
    downloadingInline: "Downloading…",
    modeLabel: "Transcription Mode",
    modeLive: "Live (1–2s after Stop)",
    modePostCall: "Post-call (zero load during call)",
    languageLabel: "Speech Language",
    gigaAmLanguageNote: "Russian (GigaAM v3)",
    autoDetect: "Auto-detect",
    backendLabel: "Acceleration (Backend)",
    backendAutoMac: "Auto (Metal GPU)",
    backendAutoOther: "Auto (GPU if available)",
    backendMetal: "Apple Metal",
    backendCuda: "NVIDIA CUDA",
    backendCpu: "CPU only",
    vocabLabel: "Custom Vocabulary (comma-separated)",
    aiHeading: "AI Conversation Summary",
    aiProviderLabel: "AI Provider",
    aiProviders: {
      disabled: "Disabled",
      local: "Local Server",
      cloud: "Cloud API",
    },
    aiPresetsLabel: "Quick Presets",
    aiBaseUrlLabel: "Base URL",
    aiModelLabel: "AI Model",
    aiModelSearchPlaceholder: "Search model…",
    aiModelCustomOption: "Enter custom model ID…",
    aiModelCustomLabel: "Custom Model ID",
    aiFetchModelsTitle: "Fetch available models from provider",
    localDetectedBadge: "Running",
    aiRecentPrefix: "Recent",
    aiAutoPickedNotice: (model) => `Auto-selected available model: ${model}`,
    aiApiKeyLabel: "API Key",
    aiApiKeyPlaceholder: "sk-… (optional for local servers)",
    aiApiKeyOptionalToggle: "Add API key (optional)",
    aiAutoAnalyzeLabel: "Auto-analyze after transcription",
    aiAutoAnalyzeHint: "Transcript still saves cleanly if the AI server is offline.",
    aiAutoTitleLabel: "Auto-title after transcription",
    aiAutoTitleHint: "Generates a concise call title from the transcript without running full AI analysis.",
    aiTestBtn: "Test AI Connection",
    aiTesting: "Testing…",
    aiPresetLabel: "Default analysis preset",
    aiPresets: {
      auto: "Auto (general)",
      daily: "Daily / Standup",
      one_on_one: "1-on-1 / Check-in",
      client: "Client / Sales",
      interview: "Interview / Hiring",
    },
    llamaHeading: "Built-in llama.cpp Server",
    llamaStatusRunning: "Running locally",
    llamaStatusReady: "Binary detected",
    llamaStatusMissing: "llama-server not found",
    llamaBinaryLabel: "Active binary",
    llamaMissingHint:
      "Install llama.cpp (on macOS: brew install llama.cpp) to start local GGUF models directly from Voxi.",
    llamaActiveModelLabel: "Managed GGUF model",
    llamaSelectModelPlaceholder: "Select an installed GGUF model…",
    llamaCustomGgufLabel: "Custom .gguf file path (optional)",
    llamaCustomGgufPlaceholder: "/Users/.../model.gguf",
    llamaStartBtn: "Start llama-server",
    llamaStopBtn: "Stop",
    llamaCatalogHeading: "Download GGUF Model (HuggingFace)",
    llamaDownloadBtn: (sizeMb) => `Download (${sizeMb} MB)`,
    llamaDownloadedTag: "On disk",
    globalShortcutLabel: "Global shortcuts",
    globalShortcutHint: "Work from any app and the system tray.",
    cleanupOpenBtn: "Clean up",
    cleanupSystemHeading: "Storage & Cleanup",
    cleanupSystemDesc: "Selectively remove downloaded models, managed engines, and temporary cache.",
    cleanupSystemBtn: "Clean up",
    cleanupTitle: "Clean up Models & Engines",
    cleanupDesc: "Select items to remove from disk. Recordings and transcripts are preserved.",
    cleanupLoading: "Calculating storage usage…",
    cleanupEmpty: "No downloaded models, local engines, or temp cache on disk.",
    cleanupSelectUnused: "Select unused",
    cleanupDeleteBtn: (sizeText) => `Delete (${sizeText})`,
    cleanupConfirmTitle: (count, sizeText) =>
      `Delete ${count} selected item(s) (${sizeText})? You can re-download them anytime.`,
    cleanupConfirmCancel: "Back",
    cleanupConfirmApply: "Delete",
    cleanupActiveTag: "Active",
    cleanupKinds: {
      model: "Model",
      engine: "Engine",
      cache: "Cache",
    },
    githubTitle: "Voxi repository on GitHub",
    checkEnv: "Check Environment",
    diagnostics: "Copy Diagnostics",
    diagnosticsTitle: "Copy redacted diagnostics report",
    setupWizard: "Launch Wizard",
    save: "Save Changes",
    cancel: "Cancel",
    navLabel: "Settings categories",
    categories: {
      speech: "Speech & Whisper",
      screen: "Screen",
      ai: "AI Summary",
      shortcuts: "Shortcuts",
      general: "General",
      system: "System",
    },
    screenHeading: "Screen Capture",
    screenDesc: "Key-frame snapshots during calls, matched to the transcript.",
    screenPrivacyHeading: "Privacy & Storage",
    screenModeLabel: "Mode",
    screenModes: {
      off: "Off",
      manual: "Manual",
      auto: "Auto",
    },
    screenScopeLabel: "Scope",
    screenScopes: {
      active_window: "Active window",
      display: "Full display",
    },
    screenResLabel: "Resolution",
    screenExcludedLabel: "Excluded apps",
    screenExcludedPlaceholder: "Add app…",
    screenExcludedRemove: (app) => `Remove ${app}`,
    screenExcludedHint: "Excluded windows are skipped or hidden from captures.",
    screenDiskBudgetLabel: "Filmstrip cache, MB",
    screenRetentionLabel: "Keep for, days",
    screenOcrLabel: "On-device OCR",
    screenOcrHint: "Search text inside slides",
    screenAutoLinkAiLabel: "Screen context in AI",
    screenAutoLinkAiHint: "Include slide text in summaries",
    generalHeading: "Language & Appearance",
    uiLanguageLabel: "Interface Language",
    shortcutsHeading: "Keyboard Shortcuts",
    shortcutsGlobalHeading: "Global",
    shortcutsAppHeading: "Navigation",
    shortcutsMediaHeading: "Playback & Markup",
    shortcutsScreenOffTag: "Screen off",
    shortcutActions: {
      recordToggle: "Start / Stop recording",
      quickSnap: "Quick screenshot",
      quickAnnotate: "Snap & Quick-Annotate HUD",
      pauseScreen: "Pause / Resume screen capture",
      searchCalls: "Search recordings",
      searchTranscript: "Search transcript",
      copyTranscript: "Copy transcript",
      openSettings: "Settings",
      playPause: "Play / Pause audio",
      seekAudio: "Seek ±5 seconds",
      undoMarkup: "Undo annotation",
      redoMarkup: "Redo annotation",
    },
    setupWizardHeading: "Initial Setup Wizard",
    setupWizardDesc: "Step-by-step check for audio permissions, Whisper engine, and model download.",
    updatesHeading: "Voxi Updates",
    updatesDesc: "Check and install new GitHub releases.",
    autoCheckUpdatesLabel: "Check for updates automatically",
    autoCheckUpdatesHint: "At startup and every 6 hours in the background",
    autoInstallUpdatesLabel: "Automatic updates",
    autoInstallUpdatesHint: "Download and install updates when idle",
    versionLabel: (v) => `Version ${v}`,
    checkUpdatesBtn: "Check for Updates",
    checkingUpdates: "Checking…",
    upToDate: (v) => `You're on the latest version (v${v})`,
    updateAvailable: (v) => `New version v${v} is available`,
    openReleaseBtn: "Release",
    installUpdateBtn: "Update & Restart",
    installingUpdate: "Downloading & installing…",
    restartingForUpdate: "Restarting Voxi to finish updating…",
    updateBusyHint: "Stop recording or wait for transcription to finish before updating.",
    envHeading: "Environment Check",
    envDesc: "Verify microphone, system audio capture, and local whisper-server availability.",
    envAllGood: "Everything looks good — no issues detected.",
    diagnosticsHeading: "Diagnostics Report",
    diagnosticsDesc: "Copy a redacted system & error summary to your clipboard.",
  },
  graph: {
    screenLabel: "Knowledge graph",
    title: "Conversation Knowledge Graph",
    subtitle: "Connections across calls, projects, people, and topics",
    searchPlaceholder: "Search graph…",
    clearSearch: "Clear search",
    allKinds: "All",
    entityKindLabels: {
      project: "Projects",
      person: "People",
      company: "Companies",
      topic: "Topics",
    },
    statsSummary: (calls, entities, links) =>
      `${calls} calls · ${entities} entities · ${links} links`,
    emptyTitle: "Knowledge graph is empty",
    emptyCopy:
      "Record or analyze a few calls so Voxi can map projects, people, and recurring topics.",
    noMatchesTitle: "No matching nodes",
    noMatchesCopy: "Try a different query or clear the category filter.",
    zoomIn: "Zoom in",
    zoomOut: "Zoom out",
    resetView: "Reset view",
    closeInspector: "Close panel",
    inspectorEmptyTag: "VOXI MEMORY",
    inspectorEmptyTitle: "Select a node on the graph",
    inspectorEmptyCopy:
      "Click an entity to inspect its chronicle across calls, or click a call to open its transcript.",
    topEntitiesHeading: "Top Entities",
    topLinksHeading: "Connected Calls",
    entityChronicleHeading: "Chronicle Across Calls",
    mentionsCount: (n) => `${n} mentions`,
    conversationHeading: "Call in Graph",
    openRecording: "Open Recording",
    relatedCallsHeading: "Connected Calls",
    entitiesInCallHeading: "Entities in Call",
    noSummaryYet: "AI summary has not been generated for this recording yet.",
    reasonSharedEntities: "Shared topics & entities",
    reasonSemantic: "Semantic link (AI)",
    hideUnanalyzed: "Hide unanalyzed",
    analyzeFromGraph: "Analyze with AI",
    analyzingFromGraph: "Analyzing…",
    batchAnalyzeBtn: (count) => `Analyze all (${count})`,
    batchProgressText: (completed, total, title) =>
      title ? `AI batch: ${completed} of ${total} · ${title}` : `AI batch: ${completed} of ${total}`,
    batchCancelBtn: "Stop",
  },
  ask: {
    screenLabel: "Ask Voxi",
    title: "Ask Voxi",
    subtitle: "Ask questions across one call or your entire archive with clickable [MM:SS] citations",
    scopeAll: (count) => `All calls (${count})`,
    scopeCurrent: (title) => `Current: ${title}`,
    newChat: "New chat",
    close: "Close",
    placeholder: "What did we decide about architecture, deadlines, or action items?..",
    send: "Ask",
    thinking: "Searching recordings…",
    citationsHeading: "Timestamp citations",
    setupAiPrompt: "Configure a local or cloud AI provider in Settings to ask questions across your calls.",
    setupAiBtn: "Configure AI",
    modelMenuLabel: "Select AI model",
    modelMenuLoading: "Loading models…",
    modelMenuUnconfigured: "No AI provider configured",
    modelOpenSettings: "AI settings…",
    emptyTitle: "Ask anything about your calls",
    emptySuggestions: [
      "What key decisions were made in recent calls?",
      "What open action items or deadlines were mentioned?",
      "Summarize architectural tradeoffs and next steps.",
    ],
  },
};

export function getStrings(lang: string | null | undefined): UiStrings {
  return resolveUiLang(lang) === "en" ? EN : RU;
}
