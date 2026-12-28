import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";

import {
  exportAiNotes,
  exportObsidian,
  pickExportFolder,
} from "../api";
import type { PendingAction } from "../hooks/useDesktopState";
import { getStrings } from "../i18n";
import {
  defaultAiTemplatesForLang,
  formatMmSs,
  matchProjectRule,
  screenshotImageUrl,
  type AiProjectRule,
  type AiSettings,
  type AiTemplate,
  type AnalysisNoteV1,
  type AnalysisPreset,
  type AnalysisV1,
  type AnnotationsV1,
  type AudioTracksAvailability,
  type ResultPathKind,
  type ScreenshotEntry,
  type ScreenshotStatus,
  type TranscriptTurn,
} from "../model";
import { AiModelPicker } from "./AiModelPicker";
import { AudioPlayer, type SeekRequest } from "./AudioPlayer";
import { CopyPathMenu } from "./CopyPathMenu";
import {
  MarkdownView,
  countMarkdownTasks,
  extractMarkdownHeadings,
  toggleMarkdownTaskLine,
} from "./MarkdownView";
import { ScreenshotAnnotator } from "./ScreenshotAnnotator";
import {
  IconCamera,
  IconCheck,
  IconClose,
  IconCopy,
  IconExport,
  IconPlay,
  IconRefresh,
  IconSearch,
  IconSparkles,
  IconTrash,
} from "./icons";

export interface TranscriptViewProps {
  conversationId: string | null;
  audioBaseUrl: string | null;
  turns: readonly TranscriptTurn[];
  analysis: AnalysisV1 | null;
  notes?: readonly AnalysisNoteV1[];
  aiTemplates?: readonly AiTemplate[];
  aiProjectRules?: readonly AiProjectRule[];
  aiExportFolder?: string | null;
  screenshots?: readonly ScreenshotEntry[];
  audioTracks: AudioTracksAvailability;
  durationMs: number;
  recordingTitle: string | null;
  recordingStatus: string | null;
  canTranscribe: boolean;
  aiConfigured: boolean;
  aiSettings?: AiSettings;
  appleIntelligenceAvailable?: boolean;
  aiModel?: string;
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
  onRunTemplates?: (
    templateIds: string[],
    customPrompt?: string | null,
    customTitle?: string | null,
  ) => void;
  onDeleteAiNote?: (noteId: string) => void;
  onUpdateAiNote?: (noteId: string, markdown: string) => Promise<boolean> | void;
  onSelectAi?: (nextAi: AiSettings) => void;
  onCancelAnalyze?: () => void;
  onSeekConsumed?: () => void;
  onCopyAnalysis: () => void;
  onCopyFullNote?: (noteId?: string) => void;
  onNotify?: (message: string, isError?: boolean) => void;
  onOpenSettings: (category?: "speech" | "screen" | "ai" | "templates") => void;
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
  onDeleteScreenshot?: (screenshotId: string) => void;
  onCopyScreenshotImage?: (screenshotId: string) => void;
  onDescribeScreenshotAi?: (screenshotId: string) => Promise<void>;
}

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

function IconFollow() {
  return (
    <svg viewBox="0 0 16 16" aria-hidden="true">
      <circle
        cx="8"
        cy="8"
        r="4.2"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.45"
      />
      <circle cx="8" cy="8" r="1.4" fill="currentColor" />
      <path
        fill="none"
        stroke="currentColor"
        strokeWidth="1.45"
        strokeLinecap="round"
        d="M8 1.7 V3.3 M8 12.7 V14.3 M1.7 8 H3.3 M12.7 8 H14.3"
      />
    </svg>
  );
}

export function TranscriptView({
  conversationId,
  audioBaseUrl,
  turns,
  analysis,
  notes = [],
  aiTemplates,
  aiProjectRules = [],
  aiExportFolder = null,
  screenshots = [],
  audioTracks,
  durationMs,
  recordingTitle,
  recordingStatus,
  canTranscribe,
  aiConfigured,
  aiSettings,
  appleIntelligenceAvailable = false,
  aiModel,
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
  onRunTemplates,
  onDeleteAiNote,
  onUpdateAiNote,
  onSelectAi,
  onCancelAnalyze,
  onSeekConsumed,
  onCopyAnalysis,
  onCopyFullNote,
  onNotify,
  onOpenSettings,
  onCopy,
  onCopyPath,
  onOpenFolder,
  onAskAboutCall,
  onSaveScreenshotAnnotations,
  onSetScreenshotStatus,
  onDeleteScreenshot,
  onCopyScreenshotImage,
  onDescribeScreenshotAi,
}: TranscriptViewProps) {
  const s = getStrings(uiLanguage).transcript;
  const resolvedTemplates = useMemo(
    () =>
      aiTemplates && aiTemplates.length > 0
        ? aiTemplates
        : defaultAiTemplatesForLang(uiLanguage),
    [aiTemplates, uiLanguage],
  );
  const [draftTitle, setDraftTitle] = useState(recordingTitle ?? "");
  const [query, setQuery] = useState("");
  const [speakerFilter, setSpeakerFilter] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const [activeTab, setActiveTab] = useState<"transcript" | "analysis" | "visuals">(
    initialTab,
  );
  const [activeScreenshotId, setActiveScreenshotId] = useState<string | null>(null);
  const [armedDeleteShotId, setArmedDeleteShotId] = useState<string | null>(null);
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
  const [copiedNote, setCopiedNote] = useState(false);
  const [exportingObsidian, setExportingObsidian] = useState(false);
  const [exportingNotes, setExportingNotes] = useState(false);
  const [activeDocId, setActiveDocId] = useState<string>(() =>
    notes.length > 0 ? notes[0].id : "legacy",
  );
  const matchedRule = useMemo(
    () => matchProjectRule(aiProjectRules, recordingTitle, turns),
    [aiProjectRules, recordingTitle, turns],
  );
  const effectiveExportFolder =
    matchedRule?.export_folder?.trim() || aiExportFolder?.trim() || null;

  const [runnerOpen, setRunnerOpen] = useState(false);
  const [selectedTemplateIds, setSelectedTemplateIds] = useState<string[]>(() => {
    const validIds = new Set(resolvedTemplates.map((t) => t.id));
    const fromRule = (matchedRule?.template_ids ?? []).filter((id) =>
      validIds.has(id),
    );
    if (fromRule.length > 0) return fromRule;
    const defaults = resolvedTemplates
      .filter((t) => t.run_by_default)
      .map((t) => t.id);
    if (defaults.length > 0) return defaults;
    return resolvedTemplates[0] ? [resolvedTemplates[0].id] : [];
  });
  const [expandedPromptId, setExpandedPromptId] = useState<string | null>(null);
  const [customPrompt, setCustomPrompt] = useState("");
  const [customTitle, setCustomTitle] = useState("");
  const [editingNoteId, setEditingNoteId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState("");
  const [showUsedPrompt, setShowUsedPrompt] = useState(false);
  const [armedDeleteNoteId, setArmedDeleteNoteId] = useState<string | null>(null);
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

  useEffect(() => {
    if (!armedDeleteShotId) return;
    const timer = window.setTimeout(() => {
      setArmedDeleteShotId(null);
    }, 3200);
    return () => window.clearTimeout(timer);
  }, [armedDeleteShotId]);

  useEffect(() => {
    if (!armedDeleteNoteId) return;
    const timer = window.setTimeout(() => setArmedDeleteNoteId(null), 3200);
    return () => window.clearTimeout(timer);
  }, [armedDeleteNoteId]);

  const prevNoteIdsRef = useRef<Set<string>>(new Set(notes.map((n) => n.id)));
  useEffect(() => {
    const prevIds = prevNoteIdsRef.current;
    const added = notes.find((n) => !prevIds.has(n.id));
    prevNoteIdsRef.current = new Set(notes.map((n) => n.id));
    if (added) {
      setActiveDocId(added.id);
      return;
    }
    if (notes.length === 0) {
      setActiveDocId("legacy");
    } else if (
      activeDocId !== "legacy" &&
      !notes.some((n) => n.id === activeDocId)
    ) {
      setActiveDocId(notes[notes.length - 1].id);
    } else if (activeDocId === "legacy" && analysis === null && notes.length > 0) {
      setActiveDocId(notes[0].id);
    }
  }, [notes, analysis, activeDocId]);

  useEffect(() => {
    const validIds = new Set(resolvedTemplates.map((t) => t.id));
    setSelectedTemplateIds((prev) => {
      const kept = prev.filter((id) => validIds.has(id));
      if (kept.length > 0) return kept;
      const defaults = resolvedTemplates
        .filter((t) => t.run_by_default)
        .map((t) => t.id);
      if (defaults.length > 0) return defaults;
      return resolvedTemplates[0] ? [resolvedTemplates[0].id] : [];
    });
  }, [resolvedTemplates]);

  const toggleTemplateSelection = (id: string) => {
    setSelectedTemplateIds((prev) =>
      prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id],
    );
  };

  const handleRunSelectedTemplates = () => {
    if (!aiConfigured) {
      onOpenSettings("ai");
      return;
    }
    const cleanPrompt = customPrompt.trim();
    const cleanTitle = customTitle.trim();
    if (selectedTemplateIds.length === 0 && !cleanPrompt) return;
    if (onRunTemplates) {
      onRunTemplates(
        selectedTemplateIds,
        cleanPrompt || null,
        cleanTitle || null,
      );
    } else {
      onAnalyze(analysisPreset);
    }
    setCustomPrompt("");
    setCustomTitle("");
    setRunnerOpen(false);
  };

  const handleExportNotes = async () => {
    if (!conversationId) return;
    setExportingNotes(true);
    try {
      let folder = effectiveExportFolder;
      if (!folder) {
        folder = await pickExportFolder();
        if (!folder) return;
      }
      const outDir = await exportAiNotes(conversationId, folder);
      onNotify?.(s.templatesExported(outDir), false);
    } catch (err) {
      onNotify?.(err instanceof Error ? err.message : String(err), true);
    } finally {
      setExportingNotes(false);
    }
  };

  const handleDeleteScreenshotClick = (shotId: string) => {
    if (!onDeleteScreenshot) return;
    if (armedDeleteShotId !== shotId) {
      setArmedDeleteShotId(shotId);
      return;
    }
    setArmedDeleteShotId(null);
    onDeleteScreenshot(shotId);
  };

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
  const noteCopiedTimerRef = useRef<number | null>(null);
  const initialFlashRef = useRef(copyFlashKey);
  const titleEscapeRef = useRef(false);

  useEffect(() => {
    return () => {
      if (turnCopiedTimerRef.current !== null) {
        window.clearTimeout(turnCopiedTimerRef.current);
      }
      if (noteCopiedTimerRef.current !== null) {
        window.clearTimeout(noteCopiedTimerRef.current);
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
    setEditingNoteId(null);
    setEditDraft("");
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
    if (initialSeek) {
      onSeekConsumedRef.current?.();
    }
    // Consume initialSeek once on mount so revisiting later doesn't replay the seek.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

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
    if (copyFlashKey <= 0 || copyFlashKey === initialFlashRef.current) return;
    initialFlashRef.current = copyFlashKey;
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

  const legacyAnalysisMarkdown = useMemo(() => {
    if (!analysis) return "";
    const parts: string[] = [];
    if (analysis.summary.trim() !== "") {
      parts.push(`## ${s.analysisSummaryHeading}\n\n${analysis.summary.trim()}`);
    }
    if (analysis.key_points.length > 0) {
      const kpLines = analysis.key_points.map((kp) => {
        const ts = `[${formatMmSs(kp.timestamp_ms)}]`;
        return kp.detail.trim()
          ? `- ${ts} **${kp.label}** — ${kp.detail.trim()}`
          : `- ${ts} **${kp.label}**`;
      });
      parts.push(`## ${s.analysisKeyPointsHeading}\n\n${kpLines.join("\n")}`);
    }
    if (analysis.action_items.length > 0) {
      const taskLines = analysis.action_items.map((item) =>
        item.owner?.trim()
          ? `- [ ] **${item.owner.trim()}:** ${item.task}`
          : `- [ ] ${item.task}`,
      );
      parts.push(`## ${s.analysisActionsHeading}\n\n${taskLines.join("\n")}`);
    }
    if (analysis.entities.length > 0) {
      const tags = analysis.entities
        .map((e) => `\`${entityKindLabel(e.kind)}: ${e.name}\``)
        .join(" ");
      parts.push(`## ${s.analysisEntitiesHeading}\n\n${tags}`);
    }
    return parts.join("\n\n");
  }, [analysis, s]);

  const getTimestampPreview = useCallback(
    (ms: number): string | undefined => {
      const idx = findTurnIndexForTimestamp(turns, ms);
      if (idx < 0) return undefined;
      const turn = turns[idx];
      const text = turn.text.trim();
      const snippet = text.length > 140 ? `${text.slice(0, 140)}…` : text;
      return `[${formatMmSs(turn.start_ms)}] ${turn.speaker}: ${snippet}`;
    },
    [turns],
  );

  const handleNoteTimestampClick = (ms: number) => {
    if (hasAudio) {
      triggerAudioSeek(ms, true);
    } else {
      jumpToTimestamp(ms);
    }
  };

  const handleRunSingleTemplate = (templateId: string) => {
    if (!aiConfigured) {
      onOpenSettings("ai");
      return;
    }
    if (analyzing || turns.length === 0) return;
    if (onRunTemplates) {
      onRunTemplates([templateId], null, null);
    } else {
      onAnalyze(analysisPreset);
    }
    setRunnerOpen(false);
  };

  const handleSaveNoteEdit = async (noteId: string) => {
    const trimmed = editDraft.trim();
    if (!trimmed) return;
    setEditingNoteId(null);
    if (onUpdateAiNote) {
      const ok = await Promise.resolve(onUpdateAiNote(noteId, editDraft));
      if (ok !== false) {
        onNotify?.(s.templatesNoteSaved, false);
      }
    }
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
            onBlur={() => {
              if (titleEscapeRef.current) {
                titleEscapeRef.current = false;
                return;
              }
              saveTitle();
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                saveTitle();
              } else if (event.key === "Escape") {
                event.preventDefault();
                titleEscapeRef.current = true;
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
                ? () => {
                    setActiveTab("analysis");
                    if (onRunTemplates) {
                      const validIds = new Set(resolvedTemplates.map((t) => t.id));
                      const fromRule = (matchedRule?.template_ids ?? []).filter(
                        (id) => validIds.has(id),
                      );
                      const defaults = resolvedTemplates
                        .filter((t) => t.run_by_default)
                        .map((t) => t.id);
                      const ids =
                        fromRule.length > 0
                          ? fromRule
                          : defaults.length > 0
                            ? defaults
                            : resolvedTemplates[0]
                              ? [resolvedTemplates[0].id]
                              : [];
                      if (ids.length > 0) {
                        onRunTemplates(ids, null, null);
                        return;
                      }
                    }
                    onAnalyze(analysisPreset);
                  }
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
            <IconRefresh />
          </button>
          <button
            type="button"
            className={`transcript-icon-btn${copied ? " is-copied" : ""}`}
            aria-label={copied ? s.copied : s.copyLabel}
            data-tooltip={copied ? s.copied : s.copyTitle}
            onClick={() => onCopy()}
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
            disabled={pending === "copy_path"}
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
            onClick={() => onOpenFolder()}
            disabled={pending === "open_folder"}
          >
            <IconFinder />
          </button>
        </div>
      </header>

      <div
        className="transcript-scroll-body"
        onWheel={() => {
          if (activeTab === "transcript" && isAudioPlaying && followPlayback) {
            setFollowPlayback(false);
          }
        }}
        onScroll={() => {
          if (
            activeTab === "transcript" &&
            isAudioPlaying &&
            followPlayback &&
            Date.now() - programmaticScrollAtRef.current > 400
          ) {
            setFollowPlayback(false);
          }
        }}
      >
        {hasAudio && (
          <AudioPlayer
            conversationId={conversationId}
            audioBaseUrl={audioBaseUrl}
            audioTracks={audioTracks}
            durationMs={durationMs}
            turns={turns}
            screenshots={screenshots}
            seekRequest={seekRequest}
            keyboardEnabled={activeTab === "transcript"}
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
                  <span>
                    {notes.length > 0
                      ? `${s.tabAnalysis} (${notes.length})`
                      : s.tabAnalysis}
                  </span>
                  {(analysis !== null || notes.length > 0) && (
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
            {turns.length > 0 && onAskAboutCall && (
              <div className="transcript-tabs-actions">
                <button
                  type="button"
                  className="pill-btn pill-btn--sm transcript-ask-btn"
                  onClick={onAskAboutCall}
                >
                  <IconSparkles />
                  <span>{s.askAboutCall}</span>
                </button>
              </div>
            )}
          </div>
        )}

        {activeTab === "transcript" && turns.length > 0 && (
          <div className="transcript-search">
            <div className="transcript-search-row">
              <div className="transcript-search__wrap">
                <span className="transcript-search__icon" aria-hidden="true">
                  <IconSearch />
                </span>
                <input
                  ref={searchInputRef}
                  type="search"
                  className="transcript-search__input"
                  aria-label={s.searchPlaceholder}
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
              {promotedScreenshots.length > 0 && (
                <button
                  type="button"
                  aria-pressed={showInlineScreenshots}
                  aria-label={s.visualsInlineToggle}
                  data-tooltip={s.visualsInlineToggle}
                  className={`transcript-icon-btn transcript-toggle-icon${
                    showInlineScreenshots ? " is-active" : ""
                  }`}
                  onClick={() => setShowInlineScreenshots((prev) => !prev)}
                >
                  <IconCamera />
                </button>
              )}
              {hasAudio && (
                <button
                  type="button"
                  aria-pressed={followPlayback}
                  aria-label={s.followPlayback}
                  data-tooltip={s.followPlayback}
                  className={`transcript-icon-btn transcript-toggle-icon${
                    followPlayback ? " is-active" : ""
                  }`}
                  onClick={() => setFollowPlayback((prev) => !prev)}
                >
                  <IconFollow />
                </button>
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
          (() => {
            const hasAnyDocs = notes.length > 0 || analysis !== null;
            const activeNote =
              activeDocId !== "legacy"
                ? notes.find((n) => n.id === activeDocId) ?? notes[0] ?? null
                : null;
            const totalSelectedCount =
              selectedTemplateIds.length + (customPrompt.trim() ? 1 : 0);

            if (analyzing && !hasAnyDocs) {
              let progressPercent: number | null = null;
              if (analysisStage === "merge") {
                progressPercent = 94;
              } else if (analysisStage) {
                const match = /^(\d+)\s*\/\s*(\d+)/.exec(analysisStage.trim());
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
                          {analysisStage}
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
            }

            if (!aiConfigured && !hasAnyDocs) {
              return (
                <div className="analysis-empty">
                  <p className="analysis-empty__copy">{s.analysisEmptyCopy}</p>
                  <button
                    type="button"
                    className="btn btn--primary"
                    onClick={() => onOpenSettings("ai")}
                  >
                    {s.analysisSetupAction}
                  </button>
                </div>
              );
            }

            const renderRunnerPanel = (standalone = false) => {
              const generatedTemplateIds = new Set(
                notes
                  .map((n) => n.template_id)
                  .filter((id): id is string => Boolean(id)),
              );
              return (
                <div
                  className={`analysis-runner${
                    standalone ? " analysis-runner--standalone" : ""
                  }`}
                >
                  <p className="analysis-runner__hint">{s.templatesQuickHint}</p>
                  <div className="analysis-runner__list">
                    {resolvedTemplates.map((tpl) => {
                      const checked = selectedTemplateIds.includes(tpl.id);
                      const expanded = expandedPromptId === tpl.id;
                      const alreadyDone = generatedTemplateIds.has(tpl.id);
                      return (
                        <div
                          key={tpl.id}
                          className={`analysis-runner__item${checked ? " is-checked" : ""}`}
                        >
                          <div className="analysis-runner__row">
                            <label className="analysis-runner__check">
                              <input
                                type="checkbox"
                                checked={checked}
                                onChange={() => toggleTemplateSelection(tpl.id)}
                              />
                              <span className="analysis-runner__name">{tpl.name}</span>
                              <code className="analysis-runner__file">{tpl.filename}</code>
                              {alreadyDone && (
                                <span
                                  className="analysis-runner__done"
                                  aria-hidden="true"
                                >
                                  ✓
                                </span>
                              )}
                            </label>
                            <div className="analysis-runner__row-actions">
                              <button
                                type="button"
                                className="btn-link analysis-runner__peek"
                                onClick={() =>
                                  setExpandedPromptId(expanded ? null : tpl.id)
                                }
                              >
                                {expanded
                                  ? s.templatesHidePrompt
                                  : s.templatesShowPrompt}
                              </button>
                              <button
                                type="button"
                                className="analysis-runner__quick-play"
                                aria-label={tpl.name}
                                title={tpl.name}
                                disabled={analyzing || turns.length === 0}
                                onClick={() => handleRunSingleTemplate(tpl.id)}
                              >
                                <IconPlay />
                              </button>
                            </div>
                          </div>
                          {expanded && (
                            <pre className="analysis-runner__prompt-preview">
                              {tpl.prompt}
                            </pre>
                          )}
                        </div>
                      );
                    })}
                  </div>

                  <div className="analysis-runner__custom">
                    <input
                      type="text"
                      className="analysis-runner__custom-title"
                      aria-label={s.templatesCustomTitlePlaceholder}
                      placeholder={s.templatesCustomTitlePlaceholder}
                      value={customTitle}
                      onChange={(e) => setCustomTitle(e.target.value)}
                    />
                    <textarea
                      className="analysis-runner__custom-prompt"
                      rows={2}
                      aria-label={s.templatesCustomPlaceholder}
                      placeholder={s.templatesCustomQuickPlaceholder}
                      value={customPrompt}
                      onChange={(e) => setCustomPrompt(e.target.value)}
                      onKeyDown={(e) => {
                        if (
                          e.key === "Enter" &&
                          (e.metaKey || e.ctrlKey) &&
                          customPrompt.trim()
                        ) {
                          e.preventDefault();
                          handleRunSelectedTemplates();
                        }
                      }}
                    />
                  </div>

                  <div className="analysis-runner__foot">
                    <div className="analysis-runner__left">
                      {aiSettings && onSelectAi && !hasAnyDocs && (
                        <AiModelPicker
                          ai={aiSettings}
                          appleIntelligenceAvailable={appleIntelligenceAvailable}
                          uiLanguage={uiLanguage}
                          onSelectAi={onSelectAi}
                          onManageProviders={() => onOpenSettings("ai")}
                        />
                      )}
                      <button
                        type="button"
                        className="btn-link"
                        onClick={() => onOpenSettings("templates")}
                      >
                        {s.templatesManageBtn}
                      </button>
                    </div>
                    <button
                      type="button"
                      className="btn btn--primary btn--compact"
                      disabled={
                        analyzing ||
                        turns.length === 0 ||
                        totalSelectedCount === 0
                      }
                      onClick={handleRunSelectedTemplates}
                    >
                      <IconSparkles />
                      <span>{s.templatesRunBtn(totalSelectedCount)}</span>
                    </button>
                  </div>
                </div>
              );
            };

            if (!hasAnyDocs) {
              return <div className="analysis-view">{renderRunnerPanel(true)}</div>;
            }

            const displayMarkdown = activeNote
              ? activeNote.markdown
              : legacyAnalysisMarkdown;
            const isEditingActive =
              activeNote !== null && editingNoteId === activeNote.id;
            const sectionPrefix = `md-sec-${activeNote?.id ?? "legacy"}`;
            const docHeadings = extractMarkdownHeadings(
              displayMarkdown,
              sectionPrefix,
            ).filter((h) => h.level <= 2);
            const taskStats = countMarkdownTasks(displayMarkdown);

            const copyActiveNoteMarkdown = () => {
              if (activeNote) {
                if (!navigator.clipboard?.writeText) {
                  onNotify?.(s.copyFailed, true);
                  return;
                }
                void navigator.clipboard
                  .writeText(activeNote.markdown)
                  .then(() => {
                    setCopiedNote(true);
                    if (noteCopiedTimerRef.current !== null) {
                      window.clearTimeout(noteCopiedTimerRef.current);
                    }
                    noteCopiedTimerRef.current = window.setTimeout(
                      () => setCopiedNote(false),
                      1_600,
                    );
                    onNotify?.(s.templatesCopiedNote, false);
                  })
                  .catch(() => {
                    onNotify?.(s.copyFailed, true);
                  });
              } else {
                onCopyAnalysis();
              }
            };

            return (
              <div className="analysis-view">
                <div className="analysis-bar">
                  <div className="analysis-doc-tabs" role="tablist">
                    {notes.map((note) => (
                      <button
                        key={note.id}
                        type="button"
                        role="tab"
                        aria-selected={activeNote?.id === note.id}
                        className={`analysis-doc-tab${
                          activeNote?.id === note.id ? " is-active" : ""
                        }`}
                        onClick={() => {
                          setActiveDocId(note.id);
                          setEditingNoteId(null);
                          setShowUsedPrompt(false);
                        }}
                      >
                        <span>{note.title}</span>
                      </button>
                    ))}
                    {analysis !== null && (
                      <button
                        type="button"
                        role="tab"
                        aria-selected={activeDocId === "legacy"}
                        className={`analysis-doc-tab${
                          activeDocId === "legacy" ? " is-active" : ""
                        }`}
                        onClick={() => {
                          setActiveDocId("legacy");
                          setEditingNoteId(null);
                          setShowUsedPrompt(false);
                        }}
                      >
                        <span>{s.templatesLegacyTab}</span>
                      </button>
                    )}
                    {aiConfigured && (
                      <button
                        type="button"
                        className={`analysis-doc-tab analysis-doc-tab--add${
                          runnerOpen ? " is-active" : ""
                        }`}
                        aria-expanded={runnerOpen}
                        onClick={() => setRunnerOpen((v) => !v)}
                      >
                        <span>{s.templatesAddBtn}</span>
                      </button>
                    )}
                  </div>

                  <div className="analysis-bar__actions">
                    {aiConfigured && aiSettings && onSelectAi && (
                      <AiModelPicker
                        ai={aiSettings}
                        appleIntelligenceAvailable={appleIntelligenceAvailable}
                        uiLanguage={uiLanguage}
                        align="right"
                        onSelectAi={onSelectAi}
                        onManageProviders={() => onOpenSettings("ai")}
                      />
                    )}
                    {aiConfigured && (
                      <button
                        type="button"
                        className="btn btn--ghost annotator-icon-btn"
                        aria-label={s.templatesRegenerateNote}
                        title={s.templatesRegenerateNote}
                        disabled={analyzing || turns.length === 0}
                        onClick={() => {
                          setEditingNoteId(null);
                          if (activeNote) {
                            if (activeNote.template_id && onRunTemplates) {
                              onRunTemplates([activeNote.template_id], null, null);
                            } else if (onRunTemplates) {
                              onRunTemplates([], activeNote.prompt_used, activeNote.title);
                            }
                          } else {
                            onAnalyze(analysisPreset);
                          }
                        }}
                      >
                        <IconRefresh />
                      </button>
                    )}
                  </div>
                </div>

                {matchedRule && (
                  <div className="analysis-rule-badge">
                    <span className="analysis-rule-badge__dot" aria-hidden="true" />
                    <span>{s.templatesProjectRuleBadge(matchedRule.name)}</span>
                    {matchedRule.export_folder && (
                      <code className="analysis-rule-badge__path">
                        {matchedRule.export_folder}
                      </code>
                    )}
                    <button
                      type="button"
                      className="btn-link"
                      onClick={() => onOpenSettings("templates")}
                    >
                      {s.templatesManageBtn}
                    </button>
                  </div>
                )}

                {analyzing && (
                  <div className="analysis-inline-progress" role="status">
                    <span className="analysis-inline-progress__dot" aria-hidden="true" />
                    <span>{analysisStage ?? s.analyzingTitle}</span>
                    {onCancelAnalyze && (
                      <button
                        type="button"
                        className="btn-link"
                        onClick={onCancelAnalyze}
                      >
                        {s.cancelAnalyzeBtn}
                      </button>
                    )}
                  </div>
                )}

                {runnerOpen && renderRunnerPanel()}

                {analysis !== null &&
                  analysis.title.trim() !== "" &&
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

                <article className="analysis-sheet">
                  <header className="analysis-sheet__bar">
                    <div className="analysis-sheet__meta-group">
                      <span className="analysis-sheet__meta">
                        {activeNote ? (
                          <>
                            <code>{activeNote.filename}</code> · {activeNote.model}
                          </>
                        ) : (
                          <>
                            <code>analysis.md</code>
                            {analysis?.model ? ` · ${analysis.model}` : ""}
                          </>
                        )}
                      </span>
                      {taskStats.total > 0 && (
                        <span
                          className={`analysis-sheet__tasks-pill${
                            taskStats.done === taskStats.total ? " is-complete" : ""
                          }`}
                        >
                          {s.templatesTasksProgress(taskStats.done, taskStats.total)}
                        </span>
                      )}
                    </div>

                    <div className="analysis-sheet__tools">
                      {activeNote && onUpdateAiNote && (
                        isEditingActive ? (
                          <>
                            <span className="analysis-editor__hint">
                              {s.templatesEditHint}
                            </span>
                            <button
                              type="button"
                              className="btn btn--ghost btn--compact"
                              onClick={() => {
                                setEditingNoteId(null);
                                setEditDraft("");
                              }}
                            >
                              {s.templatesCancelEdit}
                            </button>
                            <button
                              type="button"
                              className="btn btn--primary btn--compact"
                              disabled={pending === "update_ai_note" || !editDraft.trim()}
                              onClick={() => void handleSaveNoteEdit(activeNote.id)}
                            >
                              {s.templatesSaveNote}
                            </button>
                          </>
                        ) : (
                          <button
                            type="button"
                            className="btn-link"
                            onClick={() => {
                              setEditDraft(activeNote.markdown);
                              setEditingNoteId(activeNote.id);
                            }}
                          >
                            {s.templatesEditNote}
                          </button>
                        )
                      )}
                      {activeNote?.prompt_used && !isEditingActive && (
                        <button
                          type="button"
                          className="btn-link"
                          onClick={() => setShowUsedPrompt((v) => !v)}
                        >
                          {showUsedPrompt
                            ? s.templatesHidePrompt
                            : s.templatesShowPrompt}
                        </button>
                      )}
                      {activeNote && onDeleteAiNote && !isEditingActive && (
                        <button
                          type="button"
                          className={`btn btn--compact ${
                            armedDeleteNoteId === activeNote.id
                              ? "btn--danger-inline"
                              : "btn--ghost btn--danger-subtle"
                          }`}
                          aria-label={
                            armedDeleteNoteId === activeNote.id
                              ? s.templatesDeleteNoteConfirm
                              : s.templatesDeleteNote
                          }
                          title={s.templatesDeleteNote}
                          onClick={() => {
                            if (armedDeleteNoteId !== activeNote.id) {
                              setArmedDeleteNoteId(activeNote.id);
                              return;
                            }
                            setArmedDeleteNoteId(null);
                            onDeleteAiNote(activeNote.id);
                          }}
                        >
                          <IconTrash />
                          {armedDeleteNoteId === activeNote.id && (
                            <span>{s.templatesDeleteNoteConfirm}</span>
                          )}
                        </button>
                      )}
                    </div>
                  </header>

                  {showUsedPrompt && activeNote?.prompt_used && !isEditingActive && (
                    <pre className="analysis-runner__prompt-preview">
                      {activeNote.prompt_used}
                    </pre>
                  )}

                  {docHeadings.length >= 3 && !isEditingActive && (
                    <nav
                      className="analysis-outline"
                      aria-label={s.templatesOutlineLabel}
                    >
                      {docHeadings.map((h) => (
                        <button
                          key={h.id}
                          type="button"
                          className="analysis-outline__pill"
                          onClick={() => {
                            document
                              .getElementById(h.id)
                              ?.scrollIntoView?.({
                                behavior: "smooth",
                                block: "start",
                              });
                          }}
                        >
                          {h.text}
                        </button>
                      ))}
                    </nav>
                  )}

                  <div className="analysis-sheet__body">
                    {isEditingActive && activeNote ? (
                      <textarea
                        className="analysis-editor"
                        aria-label={s.templatesEditNote}
                        autoFocus
                        rows={Math.min(
                          28,
                          Math.max(10, editDraft.split("\n").length + 2),
                        )}
                        value={editDraft}
                        onChange={(e) => setEditDraft(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Escape") {
                            e.preventDefault();
                            setEditingNoteId(null);
                            setEditDraft("");
                          } else if (
                            e.key === "Enter" &&
                            (e.metaKey || e.ctrlKey)
                          ) {
                            e.preventDefault();
                            void handleSaveNoteEdit(activeNote.id);
                          }
                        }}
                      />
                    ) : (
                      <MarkdownView
                        markdown={displayMarkdown}
                        sectionIdPrefix={sectionPrefix}
                        onJumpTimestamp={handleNoteTimestampClick}
                        getTimestampPreview={getTimestampPreview}
                        onToggleTask={
                          activeNote && onUpdateAiNote
                            ? (lineIndex, nextChecked) => {
                                const nextMd = toggleMarkdownTaskLine(
                                  activeNote.markdown,
                                  lineIndex,
                                  nextChecked,
                                );
                                if (nextMd !== activeNote.markdown) {
                                  void onUpdateAiNote(activeNote.id, nextMd);
                                }
                              }
                            : undefined
                        }
                      />
                    )}
                  </div>

                  <footer className="analysis-sheet__footer">
                    <button
                      type="button"
                      className={`btn btn--ghost btn--compact${
                        copiedNote ? " is-copied" : ""
                      }`}
                      disabled={pending === "copy_analysis"}
                      onClick={copyActiveNoteMarkdown}
                    >
                      {copiedNote ? <IconCheck /> : <IconCopy />}
                      <span>
                        {copiedNote ? s.copied : s.templatesCopyMarkdown}
                      </span>
                    </button>
                    {onCopyFullNote && turns.length > 0 && (
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        disabled={pending === "copy_analysis"}
                        onClick={() => onCopyFullNote(activeNote?.id)}
                      >
                        <span>{s.copyAllBtn}</span>
                      </button>
                    )}
                    {conversationId && (
                      <>
                        <button
                          type="button"
                          className="btn btn--ghost btn--compact"
                          disabled={exportingNotes}
                          title={
                            effectiveExportFolder
                              ? `${s.templatesExportBtn} → ${effectiveExportFolder}`
                              : s.templatesExportChooseBtn
                          }
                          onClick={() => void handleExportNotes()}
                        >
                          <IconExport />
                          <span>{s.templatesExportBtn}</span>
                        </button>
                        <button
                          type="button"
                          className="btn btn--ghost btn--compact"
                          disabled={exportingObsidian}
                          onClick={async () => {
                            setExportingObsidian(true);
                            try {
                              const res = await exportObsidian(
                                null,
                                conversationId,
                              );
                              onNotify?.(
                                s.obsidianExported(res.output_dir),
                                false,
                              );
                            } catch (err) {
                              onNotify?.(
                                err instanceof Error
                                  ? err.message
                                  : String(err),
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
                      </>
                    )}
                  </footer>
                </article>
              </div>
            );
          })()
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
                              title={s.annotatorCopyImage}
                              aria-label={s.annotatorCopyImage}
                              onClick={() => onCopyScreenshotImage(shot.id)}
                            >
                              <IconCopy />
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
                          {onDeleteScreenshot && (
                            <button
                              type="button"
                              className={`btn btn--compact ${
                                armedDeleteShotId === shot.id
                                  ? "btn--danger-inline"
                                  : "btn--ghost btn--danger-subtle"
                              }`}
                              title={s.visualsDelete}
                              aria-label={
                                armedDeleteShotId === shot.id
                                  ? s.visualsDeleteConfirm
                                  : s.visualsDelete
                              }
                              onClick={() => handleDeleteScreenshotClick(shot.id)}
                            >
                              <IconTrash />
                              {armedDeleteShotId === shot.id && (
                                <span>{s.visualsDeleteConfirm}</span>
                              )}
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
                            {onDeleteScreenshot && (
                              <button
                                type="button"
                                className={`btn btn--compact ${
                                  armedDeleteShotId === shot.id
                                    ? "btn--danger-inline"
                                    : "btn--ghost btn--danger-subtle"
                                }`}
                                title={s.visualsDelete}
                                aria-label={
                                  armedDeleteShotId === shot.id
                                    ? s.visualsDeleteConfirm
                                    : s.visualsDelete
                                }
                                onClick={() => handleDeleteScreenshotClick(shot.id)}
                              >
                                <IconTrash />
                                {armedDeleteShotId === shot.id && (
                                  <span>{s.visualsDeleteConfirm}</span>
                                )}
                              </button>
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
            <ol className="transcript-list">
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
                            <>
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
                              <span className="turn-speaker-hint">
                                {s.renameSpeakerInlineHint}
                              </span>
                            </>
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
                          if (!navigator.clipboard?.writeText) {
                            onNotify?.(s.copyFailed, true);
                            return;
                          }
                          void navigator.clipboard
                            .writeText(line)
                            .then(() => {
                              setCopiedTurnIdx(origIndex);
                              if (turnCopiedTimerRef.current !== null) {
                                window.clearTimeout(turnCopiedTimerRef.current);
                              }
                              turnCopiedTimerRef.current = window.setTimeout(() => {
                                setCopiedTurnIdx((cur) =>
                                  cur === origIndex ? null : cur,
                                );
                              }, 1_400);
                            })
                            .catch(() => {
                              onNotify?.(s.copyFailed, true);
                            });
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
          </>
        )}
      </div>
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
            if (!onSaveScreenshotAnnotations) return false;
            return onSaveScreenshotAnnotations(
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
          onDelete={onDeleteScreenshot}
          onDescribeAi={onDescribeScreenshotAi}
        />
      )}
    </section>
  );
}
