import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { getStrings } from "../i18n";
import {
  defaultAiTemplatesForLang,
  matchProjectRule,
  type AnalysisPreset,
  type ScreenshotEntry,
} from "../model";
import { AudioPlayer, type SeekRequest } from "./AudioPlayer";
import { ScreenshotAnnotator } from "./ScreenshotAnnotator";
import { AnalysisTab } from "./transcript/AnalysisTab";
import { MemoTab } from "./transcript/MemoTab";
import {
  findTurnIndexForTimestamp,
  type TranscriptViewProps,
} from "./transcript/helpers";
import { TranscriptTab } from "./transcript/TranscriptTab";
import { TranscriptHeader, TranscriptTabsAndSearch } from "./transcript/TranscriptToolbar";
import { VisualsTab } from "./transcript/VisualsTab";

export type { TranscriptViewProps };

export function TranscriptView({
  conversationId,
  audioBaseUrl,
  turns,
  analysis,
  notes = [],
  userNotes = "",
  attendees = [],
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
  onUpdateUserNotes,
  onEnhanceUserNotes,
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
  const [activeTab, setActiveTab] = useState<"transcript" | "analysis" | "memo" | "visuals">(
    initialTab,
  );
  const [activeScreenshotId, setActiveScreenshotId] = useState<string | null>(null);
  const [showInlineScreenshots, setShowInlineScreenshots] = useState(true);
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
  const [activePlayingOrigIdx, setActivePlayingOrigIdx] = useState<number | null>(null);
  const isAudioPlayingRef = useRef(false);
  const [followPlayback, setFollowPlayback] = useState(true);
  const [activeDocId, setActiveDocId] = useState<string>(() =>
    notes.length > 0 ? notes[0].id : "legacy",
  );
  const [analysisPreset, setAnalysisPreset] = useState<AnalysisPreset>(
    defaultAnalysisPreset,
  );

  const matchedRule = useMemo(
    () => matchProjectRule(aiProjectRules, recordingTitle, turns),
    [aiProjectRules, recordingTitle, turns],
  );
  const effectiveExportFolder =
    matchedRule?.export_folder?.trim() || aiExportFolder?.trim() || null;

  const seekSeqRef = useRef(0);
  const lastConvIdRef = useRef(conversationId);
  const lastAppliedSeekSeqRef = useRef<number | null>(initialSeek?.seq ?? null);
  const turnRefs = useRef<Array<HTMLLIElement | null>>([]);
  const onSeekConsumedRef = useRef(onSeekConsumed);
  onSeekConsumedRef.current = onSeekConsumed;
  const lastAutoScrolledTurnRef = useRef<number | null>(null);
  const programmaticScrollAtRef = useRef(0);
  const initialFlashRef = useRef(copyFlashKey);
  const titleEscapeRef = useRef(false);

  useEffect(() => {
    setAnalysisPreset(defaultAnalysisPreset);
  }, [defaultAnalysisPreset]);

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
    isAudioPlayingRef.current = false;
    setActivePlayingOrigIdx(null);
    lastAutoScrolledTurnRef.current = null;
    if (initialSeek) {
      lastAppliedSeekSeqRef.current = initialSeek.seq;
      onSeekConsumedRef.current?.();
    }
  }, [conversationId, initialSeek, audioTracks.microphone, audioTracks.system]);

  const hasAudio =
    conversationId !== null && (audioTracks.microphone || audioTracks.system);

  const indexedFilteredTurnsRef = useRef<
    ReadonlyArray<{ turn: (typeof turns)[number]; origIndex: number }>
  >([]);

  const handlePlayerTimeChange = useCallback((ms: number, playingNow: boolean) => {
    isAudioPlayingRef.current = playingNow;
    if (!playingNow) {
      setActivePlayingOrigIdx((prev) => (prev === null ? prev : null));
      return;
    }
    const list = indexedFilteredTurnsRef.current;
    let lo = 0;
    let hi = list.length - 1;
    let foundIdx: number | null = null;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      const item = list[mid];
      if (ms < item.turn.start_ms) {
        hi = mid - 1;
      } else if (ms > item.turn.end_ms + 350) {
        lo = mid + 1;
      } else {
        foundIdx = item.origIndex;
        break;
      }
    }
    if (foundIdx === null) {
      const fallback = list.find(
        ({ turn }) => ms >= turn.start_ms && ms <= turn.end_ms + 350,
      );
      foundIdx = fallback ? fallback.origIndex : null;
    }
    setActivePlayingOrigIdx((prev) => (prev === foundIdx ? prev : foundIdx));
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
  indexedFilteredTurnsRef.current = indexedFilteredTurns;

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
    () => screenshots.filter((shot) => shot.status === "promoted" || shot.pinned),
    [screenshots],
  );
  const filmstripScreenshots = useMemo(
    () => screenshots.filter((shot) => shot.status === "filmstrip" && !shot.pinned),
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
    userNotes.trim().length > 0 ||
    promotedScreenshots.length > 0 ||
    filmstripScreenshots.length > 0;

  return (
    <section className="screen screen--transcript" aria-label={s.screenLabel}>
      <TranscriptHeader
        draftTitle={draftTitle}
        setDraftTitle={setDraftTitle}
        recordingTitle={recordingTitle}
        titleDirty={titleDirty}
        saveTitle={saveTitle}
        titleEscapeRef={titleEscapeRef}
        pending={pending}
        turnsCount={turns.length}
        canTranscribe={canTranscribe}
        copied={copied}
        pathCopyFlashKey={pathCopyFlashKey}
        hasAnalysis={analysis !== null}
        retranscribeLabel={retranscribeLabel}
        uiLanguage={uiLanguage}
        s={s}
        onReTranscribe={onReTranscribe}
        onOpenSettings={onOpenSettings}
        onCopy={onCopy}
        onCopyPath={onCopyPath}
        onOpenFolder={onOpenFolder}
      />

      <div
        className="transcript-scroll-body"
        onWheel={() => {
          if (activeTab === "transcript" && isAudioPlayingRef.current && followPlayback) {
            setFollowPlayback(false);
          }
        }}
        onScroll={() => {
          if (
            activeTab === "transcript" &&
            isAudioPlayingRef.current &&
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
            userNotes={userNotes}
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

        <TranscriptTabsAndSearch
          showTabs={showTabs}
          activeTab={activeTab}
          setActiveTab={setActiveTab}
          turnsCount={turns.length}
          notesCount={notes.length}
          hasUserNotes={userNotes.trim().length > 0}
          analysis={analysis}
          promotedCount={promotedScreenshots.length}
          onAskAboutCall={onAskAboutCall}
          searchInputRef={searchInputRef}
          query={query}
          setQuery={setQuery}
          normalizedQuery={normalizedQuery}
          filteredCount={indexedFilteredTurns.length}
          showInlineScreenshots={showInlineScreenshots}
          onToggleInlineScreenshots={() => setShowInlineScreenshots((prev) => !prev)}
          hasAudio={hasAudio}
          followPlayback={followPlayback}
          onToggleFollowPlayback={() => setFollowPlayback((prev) => !prev)}
          distinctSpeakers={distinctSpeakers}
          speakerFilter={speakerFilter}
          setSpeakerFilter={setSpeakerFilter}
          speakerIndexMap={speakerIndexMap}
          s={s}
        />

        <div className="transcript-panel">
          {activeTab === "analysis" ? (
            <AnalysisTab
              conversationId={conversationId}
              recordingTitle={recordingTitle}
              turns={turns}
              analysis={analysis}
              notes={notes}
              resolvedTemplates={resolvedTemplates}
              matchedRule={matchedRule}
              effectiveExportFolder={effectiveExportFolder}
              aiConfigured={aiConfigured}
              aiSettings={aiSettings}
              appleIntelligenceAvailable={appleIntelligenceAvailable}
              aiModel={aiModel}
              analyzing={analyzing}
              analysisStage={analysisStage}
              analysisPreset={analysisPreset}
              activeDocId={activeDocId}
              setActiveDocId={setActiveDocId}
              pending={pending}
              uiLanguage={uiLanguage}
              s={s}
              onOpenSettings={onOpenSettings}
              onAnalyze={onAnalyze}
              onRunTemplates={onRunTemplates}
              onDeleteAiNote={onDeleteAiNote}
              onUpdateAiNote={onUpdateAiNote}
              onSelectAi={onSelectAi}
              onCancelAnalyze={onCancelAnalyze}
              onCopyAnalysis={onCopyAnalysis}
              onCopyFullNote={onCopyFullNote}
              onApplySuggestedTitle={(title) => {
                setDraftTitle(title);
                onRenameRecording(title);
              }}
              onNoteTimestampClick={(ms) => {
                if (hasAudio) {
                  triggerAudioSeek(ms, true);
                } else {
                  jumpToTimestamp(ms);
                }
              }}
              onNotify={onNotify}
            />
          ) : activeTab === "memo" ? (
            <MemoTab
              userNotes={userNotes}
              aiConfigured={aiConfigured}
              analyzing={analyzing}
              hasTurns={turns.length > 0}
              s={s}
              onSave={(md) => onUpdateUserNotes?.(md)}
              onEnhance={
                onEnhanceUserNotes
                  ? () => {
                      setActiveTab("analysis");
                      onEnhanceUserNotes();
                    }
                  : undefined
              }
              onOpenAiSettings={() => onOpenSettings("ai")}
              onJumpTimestamp={(ms) => {
                if (hasAudio) {
                  triggerAudioSeek(ms, true);
                } else {
                  jumpToTimestamp(ms);
                }
              }}
            />
          ) : activeTab === "visuals" ? (
            <VisualsTab
              conversationId={conversationId}
              audioBaseUrl={audioBaseUrl}
              promotedScreenshots={promotedScreenshots}
              filmstripScreenshots={filmstripScreenshots}
              hasAudio={hasAudio}
              s={s}
              onOpenSettings={onOpenSettings}
              onSelectScreenshot={setActiveScreenshotId}
              onTriggerAudioSeek={triggerAudioSeek}
              onCopyScreenshotImage={onCopyScreenshotImage}
              onSetScreenshotStatus={onSetScreenshotStatus}
              onDeleteScreenshot={onDeleteScreenshot}
            />
          ) : (
            <TranscriptTab
              conversationId={conversationId}
              audioBaseUrl={audioBaseUrl}
              turns={turns}
              indexedFilteredTurns={indexedFilteredTurns}
              recordingStatus={recordingStatus}
              canTranscribe={canTranscribe}
              query={query}
              normalizedQuery={normalizedQuery}
              hasAudio={hasAudio}
              activePlayingOrigIdx={activePlayingOrigIdx}
              highlightedIdx={highlightedIdx}
              speakerIndexMap={speakerIndexMap}
              screenshotsByTurn={screenshotsByTurn}
              attendees={attendees}
              turnRefs={turnRefs}
              s={s}
              onReTranscribe={onReTranscribe}
              onOpenSettings={onOpenSettings}
              onTriggerAudioSeek={triggerAudioSeek}
              onRenameSpeaker={onRenameSpeaker}
              onSelectScreenshot={setActiveScreenshotId}
              onNotify={onNotify}
            />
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
          onJumpToAudio={hasAudio ? (ms) => triggerAudioSeek(ms, true) : undefined}
          onCopyImage={onCopyScreenshotImage}
          onSetStatus={onSetScreenshotStatus}
          onDelete={onDeleteScreenshot}
          onDescribeAi={onDescribeScreenshotAi}
        />
      )}
    </section>
  );
}
