import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";

import { exportObsidian } from "../api";
import type { PendingAction } from "../hooks/useDesktopState";
import { getStrings } from "../i18n";
import {
  formatMmSs,
  formatRecordingDateTime,
  screenshotImageUrl,
  type AnalysisPreset,
  type AnalysisV1,
  type AnnotationsV1,
  type AudioTracksAvailability,
  type RelatedRecordingSummary,
  type ResultPathKind,
  type ScreenshotEntry,
  type ScreenshotStatus,
  type TranscriptTurn,
} from "../model";
import { AudioPlayer, type SeekRequest } from "./AudioPlayer";
import { CopyPathMenu } from "./CopyPathMenu";
import { ScreenshotAnnotator } from "./ScreenshotAnnotator";
import { SelectMenu } from "./SelectMenu";
import {
  IconCamera,
  IconCheck,
  IconClose,
  IconExport,
  IconPlay,
  IconSearch,
  IconSparkles,
} from "./icons";

export interface TranscriptViewProps {
  conversationId: string | null;
  audioBaseUrl: string | null;
  turns: readonly TranscriptTurn[];
  analysis: AnalysisV1 | null;
  screenshots?: readonly ScreenshotEntry[];
  audioTracks: AudioTracksAvailability;
  durationMs: number;
  relatedRecordings: readonly RelatedRecordingSummary[];
  recordingTitle: string | null;
  recordingStatus: string | null;
  canTranscribe: boolean;
  aiConfigured: boolean;
  aiModel?: string;
  aiModelChoices?: readonly string[];
  defaultAnalysisPreset?: AnalysisPreset;
  initialTab?: "transcript" | "analysis" | "visuals";
  analyzing: boolean;
  analysisStage?: string | null;
  initialSeek?: { ms: number; seq: number } | null;
  pending: PendingAction;
  copyFlashKey: number;
  pathCopyFlashKey: number;
  uiLanguage?: string;
  searchInputRef?: RefObject<HTMLInputElement>;
  onRenameRecording: (title: string | null) => void;
  onRenameSpeaker?: (oldName: string, newName: string) => void;
  onReTranscribe: () => void;
  onAnalyze: (preset?: AnalysisPreset) => void;
  onChangeAiModel?: (model: string) => void;
  onChangeDefaultPreset?: (preset: AnalysisPreset) => void;
  onCancelAnalyze?: () => void;
  onSeekConsumed?: () => void;
  onCopyAnalysis: () => void;
  onCopyFullNote?: () => void;
  onNotify?: (message: string, isError?: boolean) => void;
  onOpenSettings: (category?: "speech" | "screen" | "ai") => void;
  onOpenRecording: (conversationId: string) => void;
  onCopy: () => void;
  onCopyPath: (kind: ResultPathKind) => void;
  onOpenFolder: () => void;
  onAskAboutCall?: () => void;
  onSaveScreenshotAnnotations?: (
    screenshotId: string,
    annotations: AnnotationsV1,
    caption: string | null,
  ) => Promise<boolean> | Promise<void> | void;
  onSetScreenshotStatus?: (
    screenshotId: string,
    status: ScreenshotStatus,
  ) => void;
  onCopyScreenshotImage?: (screenshotId: string) => void;
  onDescribeScreenshotAi?: (screenshotId: string) => Promise<void>;
}

const ANALYSIS_PRESET_ORDER: readonly AnalysisPreset[] = [
  "auto",
  "daily",
  "one_on_one",
  "client",
  "interview",
];

function findTurnIndexForTimestamp(
  turns: readonly TranscriptTurn[],
  timestampMs: number,
): number {
  if (turns.length === 0) return -1;
  const exact = turns.findIndex(
    (t) => timestampMs >= t.start_ms && timestampMs <= t.end_ms,
  );
  if (exact !== -1) return exact;

  let bestIdx = 0;
  let bestDist = Math.abs(turns[0].start_ms - timestampMs);
  for (let i = 1; i < turns.length; i++) {
    const dist = Math.abs(turns[i].start_ms - timestampMs);
    if (dist < bestDist) {
      bestDist = dist;
      bestIdx = i;
    }
  }
  return bestIdx;
}

function renderHighlightedText(text: string, normalizedQuery: string): ReactNode {
  if (!normalizedQuery) return text;
  const lower = text.toLowerCase();
  const nodes: ReactNode[] = [];
  let cursor = 0;
  let matchIdx = lower.indexOf(normalizedQuery, cursor);
  let key = 0;
  while (matchIdx !== -1) {
    if (matchIdx > cursor) {
      nodes.push(text.slice(cursor, matchIdx));
    }
    const end = matchIdx + normalizedQuery.length;
    nodes.push(
      <mark key={key++} className="turn-mark">
        {text.slice(matchIdx, end)}
      </mark>,
    );
    cursor = end;
    matchIdx = lower.indexOf(normalizedQuery, cursor);
  }
  if (nodes.length === 0) return text;
  if (cursor < text.length) {
    nodes.push(text.slice(cursor));
  }
  return nodes;
}

function IconCopy() {
  return (
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <rect
        x="5.5"
        y="5.5"
        width="8"
        height="8"
        rx="1.5"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
      />
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinejoin="round"
        d="M10.5 5.5 V3.5 A1 1 0 0 0 9.5 2.5 H3.5 A1 1 0 0 0 2.5 3.5 V9.5 A1 1 0 0 0 3.5 10.5 H5.5"
      />
    </svg>
  );
}

function IconRetranscribe() {
  return (
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinecap="round"
        strokeLinejoin="round"
        d="M13 8 A5 5 0 1 1 11.5 4.4 M13 2.5 V5.2 H10.3"
      />
    </svg>
  );
}

function IconFinder() {
  return (
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinejoin="round"
        d="M2.5 5.5 V12.5 A1 1 0 0 0 3.5 13.5 H12.5 A1 1 0 0 0 13.5 12.5 V5.5"
      />
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="1.5"
        strokeLinejoin="round"
        d="M2.5 5.5 L4.2 3.2 A1 1 0 0 1 5 2.5 H7.5 L8.5 4 H12.5 A1 1 0 0 1 13.5 5 V5.5"
      />
    </svg>
  );
}

export function TranscriptView({
  conversationId,
  audioBaseUrl,
  turns,
  analysis,
  screenshots = [],
  audioTracks,
  durationMs,
  relatedRecordings,
  recordingTitle,
  recordingStatus,
  canTranscribe,
  aiConfigured,
  aiModel,
  aiModelChoices,
  defaultAnalysisPreset = "auto",
  initialTab = "transcript",
  analyzing,
  analysisStage = null,
  initialSeek = null,
  pending,
  copyFlashKey,
  pathCopyFlashKey,
  uiLanguage,
  searchInputRef,
  onRenameRecording,
  onRenameSpeaker,
  onReTranscribe,
  onAnalyze,
  onChangeAiModel,
  onChangeDefaultPreset,
  onCancelAnalyze,
  onSeekConsumed,
  onCopyAnalysis,
  onCopyFullNote,
  onNotify,
  onOpenSettings,
  onOpenRecording,
  onCopy,
  onCopyPath,
  onOpenFolder,
  onAskAboutCall,
  onSaveScreenshotAnnotations,
  onSetScreenshotStatus,
  onCopyScreenshotImage,
  onDescribeScreenshotAi,
}: TranscriptViewProps) {
  const s = getStrings(uiLanguage).transcript;
  const gStrings = getStrings(uiLanguage).graph;
  const [draftTitle, setDraftTitle] = useState(recordingTitle ?? "");
  const [query, setQuery] = useState("");
  const [speakerFilter, setSpeakerFilter] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [activeTab, setActiveTab] = useState<"transcript" | "analysis" | "visuals">(
    initialTab,
  );
  const [activeScreenshotId, setActiveScreenshotId] = useState<string | null>(null);
  const [showInlineScreenshots, setShowInlineScreenshots] = useState(true);
  const [filmstripExpanded, setFilmstripExpanded] = useState(false);
  const [pendingJumpTs, setPendingJumpTs] = useState<number | null>(
    () => initialSeek?.ms ?? null,
  );
  const [highlightedIdx, setHighlightedIdx] = useState<number | null>(null);
  const [seekRequest, setSeekRequest] = useState<SeekRequest | null>(() =>
    initialSeek &&
    conversationId !== null &&
    (audioTracks.microphone || audioTracks.system)
      ? { ms: initialSeek.ms, autoplay: true, seq: initialSeek.seq }
      : null,
  );
  const [playbackMs, setPlaybackMs] = useState(0);
  const [isAudioPlaying, setIsAudioPlaying] = useState(false);
  const [followPlayback, setFollowPlayback] = useState(true);
  const [copiedTurnIdx, setCopiedTurnIdx] = useState<number | null>(null);
  const [actionsCopied, setActionsCopied] = useState(false);
  const [exportingObsidian, setExportingObsidian] = useState(false);
  const [analysisPreset, setAnalysisPreset] = useState<AnalysisPreset>(
    defaultAnalysisPreset,
  );
  const [editingSpeaker, setEditingSpeaker] = useState<{
    turnIndex: number;
    oldName: string;
    draft: string;
  } | null>(null);
  const seekSeqRef = useRef(0);

  useEffect(() => {
    setAnalysisPreset(defaultAnalysisPreset);
  }, [defaultAnalysisPreset]);

  const speakerIndexMap = useMemo(() => {
    const map = new Map<string, number>();
    for (const turn of turns) {
      if (turn.track === "microphone") continue;
      if (!map.has(turn.speaker)) {
        map.set(turn.speaker, map.size);
      }
    }
    return map;
  }, [turns]);

  const commitSpeakerRename = () => {
    if (!editingSpeaker) return;
    const next = editingSpeaker.draft.trim();
    const prev = editingSpeaker.oldName;
    setEditingSpeaker(null);
    if (next && next !== prev) {
      onRenameSpeaker?.(prev, next);
    }
  };
  const lastConvIdRef = useRef(conversationId);
  const lastAppliedSeekSeqRef = useRef<number | null>(initialSeek?.seq ?? null);
  const turnRefs = useRef<Array<HTMLLIElement | null>>([]);
  const onSeekConsumedRef = useRef(onSeekConsumed);
  onSeekConsumedRef.current = onSeekConsumed;
  const lastAutoScrolledTurnRef = useRef<number | null>(null);
  const programmaticScrollAtRef = useRef(0);
  const turnCopiedTimerRef = useRef<number | null>(null);
  const actionsCopiedTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (turnCopiedTimerRef.current !== null) {
        window.clearTimeout(turnCopiedTimerRef.current);
      }
      if (actionsCopiedTimerRef.current !== null) {
        window.clearTimeout(actionsCopiedTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    setDraftTitle(recordingTitle ?? "");
  }, [recordingTitle]);

  useEffect(() => {
    if (lastConvIdRef.current === conversationId) return;
    lastConvIdRef.current = conversationId;
    setQuery("");
    setSpeakerFilter(null);
    setHighlightedIdx(null);
    setPendingJumpTs(initialSeek?.ms ?? null);
    setSeekRequest(
      initialSeek &&
        conversationId !== null &&
        (audioTracks.microphone || audioTracks.system)
        ? { ms: initialSeek.ms, autoplay: true, seq: initialSeek.seq }
        : null,
    );
    setPlaybackMs(0);
    setIsAudioPlaying(false);
    lastAutoScrolledTurnRef.current = null;
    if (initialSeek) {
      lastAppliedSeekSeqRef.current = initialSeek.seq;
      onSeekConsumedRef.current?.();
    }
  }, [conversationId, initialSeek, audioTracks.microphone, audioTracks.system]);

  const hasAudio =
    conversationId !== null && (audioTracks.microphone || audioTracks.system);

  const handlePlayerTimeChange = useCallback((ms: number, playingNow: boolean) => {
    setPlaybackMs(ms);
    setIsAudioPlaying(playingNow);
  }, []);

  const triggerAudioSeek = useCallback(
    (ms: number, autoplay: boolean) => {
      if (!hasAudio) return;
      seekSeqRef.current += 1;
      setSeekRequest({ ms, autoplay, seq: seekSeqRef.current });
    },
    [hasAudio],
  );

  useEffect(() => {
    if (!initialSeek || initialSeek.seq === lastAppliedSeekSeqRef.current) {
      return;
    }
    lastAppliedSeekSeqRef.current = initialSeek.seq;
    setQuery("");
    setSpeakerFilter(null);
    setActiveTab("transcript");
    setPendingJumpTs(initialSeek.ms);
    triggerAudioSeek(initialSeek.ms, true);
    onSeekConsumedRef.current?.();
  }, [initialSeek, triggerAudioSeek]);

  useEffect(() => {
    if (copyFlashKey <= 0) return;
    setCopied(true);
    const timer = window.setTimeout(() => setCopied(false), 1_600);
    return () => window.clearTimeout(timer);
  }, [copyFlashKey]);

  useEffect(() => {
    if (activeTab !== "transcript" || pendingJumpTs === null) return;
    const idx = findTurnIndexForTimestamp(turns, pendingJumpTs);
    setPendingJumpTs(null);
    if (idx < 0) return;

    setHighlightedIdx(idx);
    programmaticScrollAtRef.current = Date.now();
    turnRefs.current[idx]?.scrollIntoView?.({
      block: "center",
      behavior: "smooth",
    });

    const timer = window.setTimeout(() => {
      setHighlightedIdx((cur) => (cur === idx ? null : cur));
    }, 2_200);
    return () => window.clearTimeout(timer);
  }, [activeTab, pendingJumpTs, turns]);

  const jumpToTimestamp = (timestampMs: number) => {
    setQuery("");
    setSpeakerFilter(null);
    setActiveTab("transcript");
    setPendingJumpTs(timestampMs);
    triggerAudioSeek(timestampMs, true);
  };

  const titleDirty = draftTitle.trim() !== (recordingTitle ?? "");
  const saveTitle = () => {
    const title = draftTitle.trim();
    if (title === (recordingTitle ?? "")) return;
    onRenameRecording(title === "" ? null : title);
  };

  const distinctSpeakers = useMemo(() => {
    const list: Array<{ speaker: string; track: "microphone" | "system" }> = [];
    const seen = new Set<string>();
    for (const turn of turns) {
      if (seen.has(turn.speaker)) continue;
      seen.add(turn.speaker);
      list.push({ speaker: turn.speaker, track: turn.track });
    }
    return list;
  }, [turns]);

  useEffect(() => {
    if (
      speakerFilter !== null &&
      !distinctSpeakers.some((item) => item.speaker === speakerFilter)
    ) {
      setSpeakerFilter(null);
    }
  }, [speakerFilter, distinctSpeakers]);

  const normalizedQuery = query.trim().toLowerCase();
  const retranscribeLabel =
    recordingStatus === "recorded" || turns.length === 0
      ? s.transcribe
      : s.reTranscribe;
  const analyzeLabel = analysis ? s.reAnalyzeBtn : s.analyzeBtn;
  const indexedFilteredTurns = useMemo(
    () =>
      turns
        .map((turn, origIndex) => ({ turn, origIndex }))
        .filter(({ turn }) => {
          if (speakerFilter !== null && turn.speaker !== speakerFilter) {
            return false;
          }
          if (!normalizedQuery) return true;
          return (
            turn.text.toLowerCase().includes(normalizedQuery) ||
            turn.speaker.toLowerCase().includes(normalizedQuery)
          );
        }),
    [turns, speakerFilter, normalizedQuery],
  );
  const activePlayingOrigIdx = useMemo(() => {
    if (!isAudioPlaying) return null;
    const found = indexedFilteredTurns.find(
      ({ turn }) => playbackMs >= turn.start_ms && playbackMs <= turn.end_ms + 350,
    );
    return found ? found.origIndex : null;
  }, [isAudioPlaying, indexedFilteredTurns, playbackMs]);

  useEffect(() => {
    if (
      activeTab !== "transcript" ||
      !followPlayback ||
      activePlayingOrigIdx === null ||
      lastAutoScrolledTurnRef.current === activePlayingOrigIdx
    ) {
      return;
    }
    lastAutoScrolledTurnRef.current = activePlayingOrigIdx;
    programmaticScrollAtRef.current = Date.now();
    turnRefs.current[activePlayingOrigIdx]?.scrollIntoView?.({
      block: "nearest",
      behavior: "smooth",
    });
  }, [activePlayingOrigIdx, followPlayback, activeTab]);

  const promotedScreenshots = useMemo(
    () =>
      screenshots.filter(
        (shot) => shot.status === "promoted" || shot.pinned,
      ),
    [screenshots],
  );
  const filmstripScreenshots = useMemo(
    () =>
      screenshots.filter(
        (shot) => shot.status === "filmstrip" && !shot.pinned,
      ),
    [screenshots],
  );
  const activeScreenshot = useMemo(
    () =>
      activeScreenshotId
        ? (screenshots.find((shot) => shot.id === activeScreenshotId) ?? null)
        : null,
    [screenshots, activeScreenshotId],
  );
  const annotatorScreenshots = useMemo(() => {
    if (!activeScreenshot) return [];
    if (promotedScreenshots.some((shot) => shot.id === activeScreenshot.id)) {
      return promotedScreenshots;
    }
    if (filmstripScreenshots.some((shot) => shot.id === activeScreenshot.id)) {
      return filmstripScreenshots;
    }
    return [activeScreenshot];
  }, [activeScreenshot, promotedScreenshots, filmstripScreenshots]);
  const screenshotsByTurn = useMemo(() => {
    const map = new Map<number, ScreenshotEntry[]>();
    if (!showInlineScreenshots || promotedScreenshots.length === 0 || turns.length === 0) {
      return map;
    }
    for (const shot of promotedScreenshots) {
      let targetIdx =
        shot.linked_turn_index !== null &&
        shot.linked_turn_index !== undefined &&
        shot.linked_turn_index < turns.length
          ? shot.linked_turn_index
          : -1;
      if (targetIdx < 0) {
        targetIdx = turns.findIndex(
          (t) =>
            shot.end_timestamp_ms >= Math.max(0, t.start_ms - 1500) &&
            shot.timestamp_ms <= t.end_ms + 2000,
        );
      }
      if (targetIdx >= 0) {
        const list = map.get(targetIdx) ?? [];
        list.push(shot);
        map.set(targetIdx, list);
      }
    }
    return map;
  }, [showInlineScreenshots, promotedScreenshots, turns]);

  const showTabs =
    turns.length > 0 ||
    analysis !== null ||
    analyzing ||
    promotedScreenshots.length > 0 ||
    filmstripScreenshots.length > 0;

  const entityKindLabel = (kind: string): string => {
    if (
      kind === "project" ||
      kind === "person" ||
      kind === "company" ||
      kind === "topic"
    ) {
      return s.entityKinds[kind];
    }
    return s.entityKinds.topic;
  };

  return (
    <section className="screen screen--transcript" aria-label={s.screenLabel}>
      <header className="transcript-header">
        <div className="transcript-title-row">
          <input
            className="transcript-title"
            aria-label={s.titlePlaceholder}
            placeholder={s.titlePlaceholder}
            value={draftTitle}
            onChange={(event) =>
              setDraftTitle(
                Array.from(event.currentTarget.value).slice(0, 200).join(""),
              )
            }
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                saveTitle();
              } else if (event.key === "Escape") {
                event.preventDefault();
                setDraftTitle(recordingTitle ?? "");
                event.currentTarget.blur();
              }
            }}
          />
          {titleDirty && (
            <button
              type="button"
              className="transcript-title-save"
              aria-label={s.saveTitleLabel}
              disabled={pending === "rename_recording"}
              onMouseDown={(e) => e.preventDefault()}
              onClick={saveTitle}
            >
              <IconCheck />
            </button>
          )}
        </div>
        <div className="transcript-toolbar" role="toolbar" aria-label={s.toolbarLabel}>
          <button
            type="button"
            className={`transcript-icon-btn${analyzing ? " is-spinning" : ""}`}
            aria-label={analyzeLabel}
            data-tooltip={
              analyzing
                ? s.analyzingTitle
                : aiConfigured
                  ? s.analyzeTooltipReady
                  : s.analyzeTooltipSetup
            }
            onClick={
              aiConfigured
                ? () => onAnalyze(analysisPreset)
                : () => onOpenSettings("ai")
            }
            disabled={analyzing || turns.length === 0}
          >
            <IconSparkles />
          </button>
          <button
            type="button"
            className={`transcript-icon-btn${pending === "re_transcribe" ? " is-spinning" : ""}`}
            aria-label={retranscribeLabel}
            data-tooltip={
              canTranscribe
                ? s.reTranscribeTooltipReady
                : s.reTranscribeTooltipSetup
            }
            onClick={canTranscribe ? onReTranscribe : () => onOpenSettings("speech")}
            disabled={pending === "re_transcribe"}
          >
            <IconRetranscribe />
          </button>
          <button
            type="button"
            className={`transcript-icon-btn${copied ? " is-copied" : ""}`}
            aria-label={copied ? s.copied : s.copyLabel}
            data-tooltip={copied ? s.copied : s.copyTitle}
            onClick={onCopy}
            disabled={pending === "copy" || turns.length === 0}
          >
            <span className="transcript-icon-swap" aria-hidden="true">
              <span className="transcript-icon-swap__copy">
                <IconCopy />
              </span>
              <span className="transcript-icon-swap__check">
                <IconCheck />
              </span>
            </span>
          </button>
          <CopyPathMenu
            disabled={pending !== null}
            flashKey={pathCopyFlashKey}
            hasAnalysis={analysis !== null}
            uiLanguage={uiLanguage}
            onSelect={onCopyPath}
          />
          <button
            type="button"
            className="transcript-icon-btn"
            aria-label={s.openFolder}
            data-tooltip={s.openFolder}
            onClick={onOpenFolder}
            disabled={pending === "open_folder"}
          >
            <IconFinder />
          </button>
        </div>
      </header>

      {hasAudio && (
        <AudioPlayer
          conversationId={conversationId}
          audioBaseUrl={audioBaseUrl}
          audioTracks={audioTracks}
          durationMs={durationMs}
          turns={turns}
          screenshots={screenshots}
          seekRequest={seekRequest}
          uiLanguage={uiLanguage}
          onTimeChange={handlePlayerTimeChange}
          onSelectScreenshot={(shot) => {
            triggerAudioSeek(shot.timestamp_ms, false);
            setActiveScreenshotId(shot.id);
          }}
        />
      )}

      {showTabs && (
        <div className="transcript-tabs-bar">
          <div className="transcript-tabs" role="tablist" aria-label={s.screenLabel}>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "transcript"}
              className={`transcript-tab${activeTab === "transcript" ? " is-active" : ""}`}
              onClick={() => setActiveTab("transcript")}
            >
              <span>
                {s.tabTranscript} ({turns.length})
              </span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "analysis"}
              className={`transcript-tab${activeTab === "analysis" ? " is-active" : ""}`}
              onClick={() => setActiveTab("analysis")}
            >
              <span className="transcript-tab__inner">
                <IconSparkles />
                <span>{s.tabAnalysis}</span>
                {analysis !== null && (
                  <span className="transcript-tab__dot" aria-hidden="true" />
                )}
              </span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "visuals"}
              className={`transcript-tab${activeTab === "visuals" ? " is-active" : ""}`}
              onClick={() => setActiveTab("visuals")}
            >
              <span className="transcript-tab__inner">
                <IconCamera />
                <span>
                  {s.tabVisuals} ({promotedScreenshots.length})
                </span>
              </span>
            </button>
          </div>
          <div className="transcript-tabs-actions">
            {promotedScreenshots.length > 0 && activeTab === "transcript" && (
              <button
                type="button"
                aria-pressed={showInlineScreenshots}
                className={`pill-btn pill-btn--sm transcript-follow-btn${
                  showInlineScreenshots ? " is-active" : ""
                }`}
                onClick={() => setShowInlineScreenshots((prev) => !prev)}
              >
                <IconCamera />
                <span>{s.visualsInlineToggle}</span>
              </button>
            )}
            {hasAudio && turns.length > 0 && activeTab === "transcript" && (
              <button
                type="button"
                aria-pressed={followPlayback}
                className={`pill-btn pill-btn--sm transcript-follow-btn${
                  followPlayback ? " is-active" : ""
                }`}
                onClick={() => setFollowPlayback((prev) => !prev)}
              >
                <span>{s.followPlayback}</span>
              </button>
            )}
            {turns.length > 0 && onAskAboutCall && (
              <button
                type="button"
                className="pill-btn pill-btn--sm transcript-ask-btn"
                onClick={onAskAboutCall}
              >
                <IconSparkles />
                <span>{s.askAboutCall}</span>
              </button>
            )}
          </div>
        </div>
      )}

      {activeTab === "transcript" && turns.length > 0 && (
        <div className="transcript-search">
          <div className="transcript-search__wrap">
            <span className="transcript-search__icon" aria-hidden="true">
              <IconSearch />
            </span>
            <input
              ref={searchInputRef}
              type="search"
              className="transcript-search__input"
              placeholder={s.searchPlaceholder}
              value={query}
              onChange={(e) => setQuery(e.currentTarget.value)}
            />
            {normalizedQuery.length > 0 && (
              <div className="transcript-search__end">
                <span className="transcript-search__count">
                  {s.searchCount(indexedFilteredTurns.length, turns.length)}
                </span>
                <button
                  type="button"
                  className="transcript-search__clear"
                  aria-label={s.clearSearch}
                  onClick={() => setQuery("")}
                >
                  <IconClose />
                </button>
              </div>
            )}
          </div>
          {distinctSpeakers.length >= 2 && (
            <div
              className="transcript-speaker-filters"
              role="group"
              aria-label={s.speakerFilterLabel}
            >
              <button
                type="button"
                aria-pressed={speakerFilter === null}
                className={`pill-btn pill-btn--sm speaker-filter-chip${
                  speakerFilter === null ? " is-active" : ""
                }`}
                onClick={() => setSpeakerFilter(null)}
              >
                {s.speakerFilterAll}
              </button>
              {distinctSpeakers.map((item) => {
                const active = speakerFilter === item.speaker;
                const colorClass =
                  item.track === "microphone"
                    ? "turn-speaker--mic"
                    : `turn-speaker--sys turn-speaker--sys-${
                        (speakerIndexMap.get(item.speaker) ?? 0) % 4
                      }`;
                return (
                  <button
                    key={item.speaker}
                    type="button"
                    aria-pressed={active}
                    className={`pill-btn pill-btn--sm speaker-filter-chip ${colorClass}${
                      active ? " is-active" : ""
                    }`}
                    onClick={() =>
                      setSpeakerFilter((cur) =>
                        cur === item.speaker ? null : item.speaker,
                      )
                    }
                  >
                    {item.speaker}
                  </button>
                );
              })}
            </div>
          )}
        </div>
      )}

      <div className="transcript-panel">
        {activeTab === "analysis" ? (
          analyzing ? (
            (() => {
              let progressPercent: number | null = null;
              if (analysisStage === "merge") {
                progressPercent = 94;
              } else if (analysisStage) {
                const match = /^(\d+)\s*\/\s*(\d+)$/.exec(analysisStage.trim());
                if (match) {
                  const done = Number(match[1]);
                  const total = Math.max(1, Number(match[2]));
                  const ratio = Math.max(0, Math.min(1, done / total));
                  progressPercent = Math.round(14 + ratio * 74);
                }
              }
              return (
                <div className="analysis-empty analysis-loader">
                  <div className="analysis-loader__orb" aria-hidden="true">
                    <span className="analysis-loader__ring" />
                    <span className="analysis-loader__core">
                      <IconSparkles />
                    </span>
                  </div>
                  <p className="analysis-empty__title">{s.analyzingTitle}</p>
                  {(aiModel || analysisStage) && (
                    <div className="analysis-loader__meta">
                      {aiModel && (
                        <span className="analysis-loader__pill">{aiModel}</span>
                      )}
                      {analysisStage && (
                        <span
                          className="analysis-loader__pill is-stage"
                          role="status"
                        >
                          {s.analysisStagePart(analysisStage)}
                        </span>
                      )}
                    </div>
                  )}
                  <div
                    className="processing-progress analysis-progress"
                    role="progressbar"
                    aria-label={s.analyzingTitle}
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-valuenow={progressPercent ?? undefined}
                  >
                    <div
                      className={`processing-progress__fill analysis-loader__fill${
                        progressPercent === null
                          ? " processing-progress__fill--indeterminate"
                          : ""
                      }`}
                      style={
                        progressPercent !== null
                          ? { width: `${progressPercent}%` }
                          : undefined
                      }
                    />
                  </div>
                  <div className="analysis-loader__skeleton" aria-hidden="true">
                    <span className="analysis-loader__bar" />
                    <span className="analysis-loader__bar is-mid" />
                    <span className="analysis-loader__bar is-short" />
                  </div>
                  <p className="analysis-empty__copy">{s.analyzingCopy}</p>
                  {onCancelAnalyze && (
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      onClick={onCancelAnalyze}
                    >
                      {s.cancelAnalyzeBtn}
                    </button>
                  )}
                </div>
              );
            })()
          ) : analysis === null ? (
            <div className="analysis-empty">
              <p className="analysis-empty__copy">{s.analysisEmptyCopy}</p>
              <div className="analysis-empty__controls">
                {aiConfigured && (
                  <div className="analysis-empty__selects">
                    {aiModel && aiModelChoices && aiModelChoices.length > 0 && onChangeAiModel && (
                      <div className="analysis-model-select">
                        <SelectMenu
                          ariaLabel={s.aiModelLabel}
                          searchable={aiModelChoices.length > 6}
                          value={aiModel}
                          options={aiModelChoices.map((id) => ({
                            value: id,
                            label: id,
                          }))}
                          onChange={onChangeAiModel}
                        />
                      </div>
                    )}
                    <div className="analysis-preset-select">
                      <SelectMenu
                        ariaLabel={s.analysisPresetLabel}
                        value={analysisPreset}
                        options={ANALYSIS_PRESET_ORDER.map((preset) => ({
                          value: preset,
                          label: s.analysisPresets[preset],
                        }))}
                        onChange={(val) => {
                          const next = val as AnalysisPreset;
                          setAnalysisPreset(next);
                          onChangeDefaultPreset?.(next);
                        }}
                      />
                    </div>
                  </div>
                )}
                <div className="analysis-empty__cta">
                  <button
                    type="button"
                    className="btn btn--primary"
                    disabled={turns.length === 0}
                    onClick={
                      aiConfigured
                        ? () => onAnalyze(analysisPreset)
                        : () => onOpenSettings("ai")
                    }
                  >
                    {aiConfigured ? s.analysisEmptyAction : s.analysisSetupAction}
                  </button>
                </div>
              </div>
            </div>
          ) : (
            <div className="analysis-view">
              <div className="analysis-toolbar">
                <span className="analysis-model-badge">
                  {s.analysisModelLabel}: {analysis.model}
                </span>
                <div className="analysis-toolbar__actions">
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    disabled={pending === "copy_analysis"}
                    onClick={onCopyAnalysis}
                  >
                    {s.analysisCopyBtn}
                  </button>
                  {onCopyFullNote && turns.length > 0 && (
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      disabled={pending === "copy_analysis"}
                      onClick={onCopyFullNote}
                    >
                      {s.copyAllBtn}
                    </button>
                  )}
                  {conversationId && (
                    <button
                      type="button"
                      className="btn btn--ghost btn--compact"
                      disabled={exportingObsidian}
                      onClick={async () => {
                        setExportingObsidian(true);
                        try {
                          const res = await exportObsidian(null, conversationId);
                          onNotify?.(s.obsidianExported(res.output_dir), false);
                        } catch (err) {
                          onNotify?.(
                            err instanceof Error ? err.message : String(err),
                            true,
                          );
                        } finally {
                          setExportingObsidian(false);
                        }
                      }}
                    >
                      <IconExport />
                      <span>{s.exportObsidian}</span>
                    </button>
                  )}
                  {aiConfigured && aiModel && aiModelChoices && aiModelChoices.length > 0 && onChangeAiModel && (
                    <div className="analysis-model-select">
                      <SelectMenu
                        ariaLabel={s.aiModelLabel}
                        searchable={aiModelChoices.length > 6}
                        value={aiModel}
                        options={aiModelChoices.map((id) => ({
                          value: id,
                          label: id,
                        }))}
                        onChange={onChangeAiModel}
                      />
                    </div>
                  )}
                  {aiConfigured && (
                    <div className="analysis-preset-select">
                      <SelectMenu
                        ariaLabel={s.analysisPresetLabel}
                        value={analysisPreset}
                        options={ANALYSIS_PRESET_ORDER.map((preset) => ({
                          value: preset,
                          label: s.analysisPresets[preset],
                        }))}
                        onChange={(val) => {
                          const next = val as AnalysisPreset;
                          setAnalysisPreset(next);
                          onChangeDefaultPreset?.(next);
                        }}
                      />
                    </div>
                  )}
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    disabled={analyzing || turns.length === 0}
                    onClick={
                      aiConfigured
                        ? () => onAnalyze(analysisPreset)
                        : () => onOpenSettings("ai")
                    }
                  >
                    {s.reAnalyzeBtn}
                  </button>
                </div>
              </div>

              {analysis.summary.trim() !== "" && (
                <section className="analysis-card">
                  <h3 className="analysis-card__heading">
                    {s.analysisSummaryHeading}
                  </h3>
                  {analysis.title.trim() !== "" &&
                    analysis.title.trim() !== (recordingTitle ?? "").trim() && (
                      <div className="analysis-title-suggestion">
                        <span className="analysis-title-suggestion__text">
                          {analysis.title}
                        </span>
                        <button
                          type="button"
                          className="btn btn--ghost btn--compact"
                          onClick={() => {
                            setDraftTitle(analysis.title);
                            onRenameRecording(analysis.title);
                          }}
                        >
                          {s.analysisApplyTitle}
                        </button>
                      </div>
                    )}
                  <p className="analysis-summary">{analysis.summary}</p>
                </section>
              )}

              {analysis.key_points.length > 0 && (
                <section className="analysis-card">
                  <div className="analysis-card__head">
                    <h3 className="analysis-card__heading">
                      {s.analysisKeyPointsHeading}
                    </h3>
                    <span className="analysis-card__hint">
                      {s.analysisJumpHint}
                    </span>
                  </div>
                  <div className="analysis-keypoints">
                    {analysis.key_points.map((kp, idx) => (
                      <button
                        key={`${kp.timestamp_ms}-${idx}`}
                        type="button"
                        className="analysis-keypoint"
                        onClick={() => jumpToTimestamp(kp.timestamp_ms)}
                      >
                        <span className="analysis-keypoint__ts">
                          [{formatMmSs(kp.timestamp_ms)}]
                        </span>
                        <span className="analysis-keypoint__body">
                          <strong>{kp.label}</strong>
                          {kp.detail && <span>{kp.detail}</span>}
                        </span>
                      </button>
                    ))}
                  </div>
                </section>
              )}

              <section className="analysis-card">
                <div className="analysis-card__head">
                  <h3 className="analysis-card__heading">
                    {s.analysisActionsHeading}
                  </h3>
                  {analysis.action_items.length > 0 && (
                    <button
                      type="button"
                      className={`btn btn--ghost btn--compact${
                        actionsCopied ? " is-copied" : ""
                      }`}
                      onClick={() => {
                        const md = analysis.action_items
                          .map((item) =>
                            item.owner
                              ? `- [ ] ${item.owner}: ${item.task}`
                              : `- [ ] ${item.task}`,
                          )
                          .join("\n");
                        void navigator.clipboard?.writeText(md).catch(() => {});
                        setActionsCopied(true);
                        if (actionsCopiedTimerRef.current !== null) {
                          window.clearTimeout(actionsCopiedTimerRef.current);
                        }
                        actionsCopiedTimerRef.current = window.setTimeout(
                          () => setActionsCopied(false),
                          1_600,
                        );
                        onNotify?.(s.actionsCopied);
                      }}
                    >
                      <span>{actionsCopied ? s.copied : s.copyActionsBtn}</span>
                    </button>
                  )}
                </div>
                {analysis.action_items.length === 0 ? (
                  <p className="analysis-muted">{s.analysisNoActions}</p>
                ) : (
                  <ul className="analysis-actions-list">
                    {analysis.action_items.map((item, idx) => (
                      <li key={idx} className="analysis-action">
                        {item.owner && (
                          <span className="analysis-action__owner">
                            {item.owner}
                          </span>
                        )}
                        <span>{item.task}</span>
                      </li>
                    ))}
                  </ul>
                )}
              </section>

              {analysis.entities.length > 0 && (
                <section className="analysis-card">
                  <h3 className="analysis-card__heading">
                    {s.analysisEntitiesHeading}
                  </h3>
                  <div className="analysis-entities">
                    {analysis.entities.map((entity, idx) => (
                      <span
                        key={`${entity.kind}-${entity.name}-${idx}`}
                        className={`analysis-entity analysis-entity--${entity.kind}`}
                      >
                        <span className="analysis-entity__kind">
                          {entityKindLabel(entity.kind)}
                        </span>
                        <span>{entity.name}</span>
                      </span>
                    ))}
                  </div>
                </section>
              )}

              {relatedRecordings.length > 0 && (
                <section className="analysis-card">
                  <h3 className="analysis-card__heading">
                    {s.relatedCallsHeading}
                  </h3>
                  <div className="related-calls-list">
                    {relatedRecordings.map((rel) => (
                      <button
                        key={rel.conversation_id}
                        type="button"
                        className="related-call-item"
                        onClick={() => onOpenRecording(rel.conversation_id)}
                      >
                        <div className="related-call-item__main">
                          <strong>{rel.title}</strong>
                          <span>
                            {rel.reason ||
                              (rel.relation === "ai_related"
                                ? gStrings.reasonSemantic
                                : gStrings.reasonSharedEntities)}
                          </span>
                        </div>
                        <div className="related-call-item__meta">
                          <span>
                            {formatRecordingDateTime(
                              rel.created_at_ms,
                              uiLanguage ?? "ru",
                            )}
                          </span>
                          <span className="related-call-item__action">
                            {s.openRelatedCall} →
                          </span>
                        </div>
                      </button>
                    ))}
                  </div>
                </section>
              )}
            </div>
          )
        ) : activeTab === "visuals" ? (
          <div className="visuals-panel">
            {promotedScreenshots.length === 0 ? (
              <div className="visuals-empty">
                <div className="visuals-empty__icon" aria-hidden="true">
                  <IconCamera />
                </div>
                <p className="visuals-empty__title">{s.visualsEmpty}</p>
                <p className="visuals-empty__hint">{s.visualsEmptyHint}</p>
                <button
                  type="button"
                  className="btn btn--ghost btn--compact"
                  onClick={() => onOpenSettings("screen")}
                >
                  <span>{s.visualsConfigureBtn}</span>
                </button>
              </div>
            ) : (
              <div className="visuals-grid">
                {promotedScreenshots.map((shot) => {
                  const url = conversationId
                    ? screenshotImageUrl(audioBaseUrl, conversationId, shot.relative_path)
                    : undefined;
                  return (
                    <article key={shot.id} className="visual-card">
                      <button
                        type="button"
                        className="visual-card__thumb"
                        onClick={() => setActiveScreenshotId(shot.id)}
                      >
                        {url && (
                          <img
                            src={url}
                            alt={shot.caption || shot.window_title || "Screenshot"}
                          />
                        )}
                        <span className="visual-card__ts">
                          {formatMmSs(shot.timestamp_ms)}
                        </span>
                      </button>
                      <div className="visual-card__body">
                        <div className="visual-card__tags">
                          <span className="visual-card__tag">
                            {shot.trigger === "manual"
                              ? s.visualsManual
                              : shot.pinned
                                ? s.visualsPinned
                                : s.visualsAuto}
                          </span>
                          {shot.annotations.items.length > 0 && (
                            <span className="visual-card__tag is-accent">
                              {s.visualsAnnotationsCount(shot.annotations.items.length)}
                            </span>
                          )}
                        </div>
                        {(shot.app_name || shot.window_title) && (
                          <p className="visual-card__window">
                            {[shot.app_name, shot.window_title]
                              .filter(Boolean)
                              .join(" — ")}
                          </p>
                        )}
                        {shot.caption && (
                          <p className="visual-card__caption">{shot.caption}</p>
                        )}
                        <div className="visual-card__actions">
                          {hasAudio && (
                            <button
                              type="button"
                              className="btn btn--ghost btn--compact"
                              onClick={() => triggerAudioSeek(shot.timestamp_ms, true)}
                            >
                              <IconPlay />
                              <span>{formatMmSs(shot.timestamp_ms)}</span>
                            </button>
                          )}
                          {onCopyScreenshotImage && (
                            <button
                              type="button"
                              className="btn btn--ghost btn--compact"
                              onClick={() => onCopyScreenshotImage(shot.id)}
                            >
                              <span>{s.annotatorCopyImage}</span>
                            </button>
                          )}
                          {onSetScreenshotStatus && (
                            <button
                              type="button"
                              className="btn btn--ghost btn--compact"
                              onClick={() =>
                                onSetScreenshotStatus(shot.id, "filmstrip")
                              }
                            >
                              <span>{s.visualsDismiss}</span>
                            </button>
                          )}
                        </div>
                      </div>
                    </article>
                  );
                })}
              </div>
            )}

            {filmstripScreenshots.length > 0 && (
              <section className="filmstrip-section">
                <button
                  type="button"
                  className="filmstrip-toggle"
                  aria-expanded={filmstripExpanded}
                  onClick={() => setFilmstripExpanded((v) => !v)}
                >
                  <span>{s.filmstripTitle(filmstripScreenshots.length)}</span>
                  <span>{filmstripExpanded ? "▾" : "▸"}</span>
                </button>
                {filmstripExpanded && (
                  <div className="filmstrip-strip">
                    {filmstripScreenshots.map((shot) => {
                      const url = conversationId
                        ? screenshotImageUrl(
                            audioBaseUrl,
                            conversationId,
                            shot.relative_path,
                          )
                        : undefined;
                      return (
                        <div key={shot.id} className="filmstrip-card">
                          <button
                            type="button"
                            className="filmstrip-card__thumb"
                            onClick={() => setActiveScreenshotId(shot.id)}
                          >
                            {url && (
                              <img
                                src={url}
                                alt={shot.window_title || "Filmstrip frame"}
                              />
                            )}
                            <span>{formatMmSs(shot.timestamp_ms)}</span>
                          </button>
                          <div className="filmstrip-card__actions">
                            {onSetScreenshotStatus && (
                              <>
                                <button
                                  type="button"
                                  className="btn btn--primary btn--compact"
                                  onClick={() =>
                                    onSetScreenshotStatus(shot.id, "promoted")
                                  }
                                >
                                  <span>{s.visualsPromote}</span>
                                </button>
                                <button
                                  type="button"
                                  className="btn btn--ghost btn--compact"
                                  onClick={() =>
                                    onSetScreenshotStatus(shot.id, "dismissed")
                                  }
                                >
                                  <span>{s.visualsDismiss}</span>
                                </button>
                              </>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                )}
              </section>
            )}
          </div>
        ) : turns.length === 0 ? (
          <div className="transcript-empty">
            <p>
              {recordingStatus === "recorded" ? s.emptyRecorded : s.emptyNoSpeech}
            </p>
            <button
              type="button"
              className="btn btn--primary"
              onClick={canTranscribe ? onReTranscribe : () => onOpenSettings("speech")}
            >
              {canTranscribe ? s.transcribeNow : s.setupWhisper}
            </button>
          </div>
        ) : indexedFilteredTurns.length === 0 ? (
          <p className="transcript-empty">{s.noSearchResults(query)}</p>
        ) : (
          <>
            <ol
              className="transcript-list"
              onWheel={() => {
                if (isAudioPlaying && followPlayback) {
                  setFollowPlayback(false);
                }
              }}
              onScroll={() => {
                if (
                  isAudioPlaying &&
                  followPlayback &&
                  Date.now() - programmaticScrollAtRef.current > 400
                ) {
                  setFollowPlayback(false);
                }
              }}
            >
              {indexedFilteredTurns.map(({ turn, origIndex }) => {
                const isActivePlayback = origIndex === activePlayingOrigIdx;
                const itemClasses = [
                  highlightedIdx === origIndex ? "is-highlighted" : "",
                  isActivePlayback ? "is-playing" : "",
                ]
                  .filter(Boolean)
                  .join(" ");

                return (
                  <li
                    key={`${turn.start_ms}-${turn.end_ms}-${origIndex}`}
                    ref={(node) => {
                      turnRefs.current[origIndex] = node;
                    }}
                    className={itemClasses || undefined}
                  >
                    <div className="turn-meta">
                      {hasAudio ? (
                        <button
                          type="button"
                          className={`turn-time-btn${isActivePlayback ? " is-active" : ""}`}
                          title={s.jumpPlayTurn}
                          onClick={() => triggerAudioSeek(turn.start_ms, true)}
                        >
                          <span className="turn-time-btn__icon" aria-hidden="true">
                            <IconPlay />
                          </span>
                          <span>
                            {formatMmSs(turn.start_ms)}–{formatMmSs(turn.end_ms)}
                          </span>
                        </button>
                      ) : (
                        <span className="turn-time">
                          {formatMmSs(turn.start_ms)}–{formatMmSs(turn.end_ms)}
                        </span>
                      )}
                      {(() => {
                        const speakerColorClass =
                          turn.track === "microphone"
                            ? "turn-speaker--mic"
                            : `turn-speaker--sys turn-speaker--sys-${
                                (speakerIndexMap.get(turn.speaker) ?? 0) % 4
                              }`;

                        if (editingSpeaker && editingSpeaker.turnIndex === origIndex) {
                          return (
                            <input
                              type="text"
                              className="turn-speaker-edit"
                              autoFocus
                              aria-label={s.renameSpeakerSave}
                              value={editingSpeaker.draft}
                              onChange={(e) =>
                                setEditingSpeaker({
                                  ...editingSpeaker,
                                  draft: e.target.value,
                                })
                              }
                              onKeyDown={(e) => {
                                if (e.key === "Enter") {
                                  e.preventDefault();
                                  commitSpeakerRename();
                                } else if (e.key === "Escape") {
                                  e.preventDefault();
                                  setEditingSpeaker(null);
                                }
                              }}
                              onBlur={commitSpeakerRename}
                            />
                          );
                        }

                        if (onRenameSpeaker) {
                          return (
                            <button
                              type="button"
                              className={`turn-speaker turn-speaker-btn ${speakerColorClass}`}
                              title={s.renameSpeakerHint}
                              onClick={() =>
                                setEditingSpeaker({
                                  turnIndex: origIndex,
                                  oldName: turn.speaker,
                                  draft: turn.speaker,
                                })
                              }
                            >
                              {turn.speaker}
                            </button>
                          );
                        }

                        return (
                          <strong className={`turn-speaker ${speakerColorClass}`}>
                            {turn.speaker}
                          </strong>
                        );
                      })()}
                      <button
                        type="button"
                        className={`turn-copy-btn${
                          copiedTurnIdx === origIndex ? " is-copied" : ""
                        }`}
                        aria-label={s.copyTurn}
                        title={s.copyTurn}
                        onClick={() => {
                          const line = `[${formatMmSs(turn.start_ms)}] ${turn.speaker}: ${turn.text}`;
                          void navigator.clipboard?.writeText(line).catch(() => {});
                          setCopiedTurnIdx(origIndex);
                          if (turnCopiedTimerRef.current !== null) {
                            window.clearTimeout(turnCopiedTimerRef.current);
                          }
                          turnCopiedTimerRef.current = window.setTimeout(() => {
                            setCopiedTurnIdx((cur) =>
                              cur === origIndex ? null : cur,
                            );
                          }, 1_400);
                        }}
                      >
                        {copiedTurnIdx === origIndex ? (
                          <IconCheck />
                        ) : (
                          <IconCopy />
                        )}
                      </button>
                    </div>
                    <p className="turn-text">
                      {renderHighlightedText(turn.text, normalizedQuery)}
                    </p>
                    {(() => {
                      const turnShots = screenshotsByTurn.get(origIndex);
                      if (!turnShots || turnShots.length === 0 || !conversationId) {
                        return null;
                      }
                      return (
                        <div className="turn-screenshots">
                          {turnShots.map((shot) => {
                            const url = screenshotImageUrl(
                              audioBaseUrl,
                              conversationId,
                              shot.relative_path,
                            );
                            if (!url) return null;
                            return (
                              <button
                                key={shot.id}
                                type="button"
                                className="turn-shot-card"
                                onClick={() => setActiveScreenshotId(shot.id)}
                              >
                                <img src={url} alt={shot.caption || shot.window_title || ""} />
                                <div className="turn-shot-card__meta">
                                  <span>{formatMmSs(shot.timestamp_ms)}</span>
                                  {shot.annotations.items.length > 0 && (
                                    <span className="turn-shot-card__badge">
                                      {s.visualsAnnotationsCount(shot.annotations.items.length)}
                                    </span>
                                  )}
                                  {(shot.caption || shot.window_title) && (
                                    <span className="turn-shot-card__title">
                                      {shot.caption || shot.window_title}
                                    </span>
                                  )}
                                </div>
                              </button>
                            );
                          })}
                        </div>
                      );
                    })()}
                  </li>
                );
              })}
            </ol>

            {relatedRecordings.length > 0 && analysis === null && (
              <section className="analysis-card transcript-related-card">
                <h3 className="analysis-card__heading">
                  {s.relatedCallsHeading}
                </h3>
                <div className="related-calls-list">
                  {relatedRecordings.map((rel) => (
                    <button
                      key={rel.conversation_id}
                      type="button"
                      className="related-call-item"
                      onClick={() => onOpenRecording(rel.conversation_id)}
                    >
                      <div className="related-call-item__main">
                        <strong>{rel.title}</strong>
                        <span>
                          {rel.reason ||
                            (rel.relation === "ai_related"
                              ? gStrings.reasonSemantic
                              : gStrings.reasonSharedEntities)}
                        </span>
                      </div>
                      <div className="related-call-item__meta">
                        <span>
                          {formatRecordingDateTime(
                            rel.created_at_ms,
                            uiLanguage ?? "ru",
                          )}
                        </span>
                        <span className="related-call-item__action">
                          {s.openRelatedCall} →
                        </span>
                      </div>
                    </button>
                  ))}
                </div>
              </section>
            )}
          </>
        )}
      </div>

      {activeScreenshot && conversationId && (
        <ScreenshotAnnotator
          conversationId={conversationId}
          screenshot={activeScreenshot}
          screenshots={annotatorScreenshots}
          audioBaseUrl={audioBaseUrl}
          uiLanguage={uiLanguage}
          aiEnabled={aiConfigured}
          onSave={async (annotations, caption) => {
            await onSaveScreenshotAnnotations?.(
              activeScreenshot.id,
              annotations,
              caption,
            );
          }}
          onClose={() => setActiveScreenshotId(null)}
          onSelectScreenshot={setActiveScreenshotId}
          onJumpToAudio={
            hasAudio ? (ms) => triggerAudioSeek(ms, true) : undefined
          }
          onCopyImage={onCopyScreenshotImage}
          onSetStatus={onSetScreenshotStatus}
          onDescribeAi={onDescribeScreenshotAi}
        />
      )}
    </section>
  );
}
