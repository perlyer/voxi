import { memo, useEffect, useMemo, useRef, useState, type MutableRefObject } from "react";

import { listPeople } from "../../api";
import type { UiStrings } from "../../i18n";
import {
  formatMmSs,
  type CalendarAttendee,
  type ScreenshotEntry,
  type TranscriptTurn,
} from "../../model";
import { screenshotThumbnailUrl } from "../annotator/AnnotatorFooter";
import { IconCheck, IconCopy, IconPlay } from "../icons";
import { renderHighlightedText } from "./helpers";

export interface TranscriptTabProps {
  conversationId: string | null;
  audioBaseUrl: string | null;
  turns: readonly TranscriptTurn[];
  indexedFilteredTurns: ReadonlyArray<{ turn: TranscriptTurn; origIndex: number }>;
  recordingStatus: string | null;
  canTranscribe: boolean;
  query: string;
  normalizedQuery: string;
  hasAudio: boolean;
  activePlayingOrigIdx: number | null;
  highlightedIdx: number | null;
  speakerIndexMap: ReadonlyMap<string, number>;
  screenshotsByTurn: ReadonlyMap<number, ScreenshotEntry[]>;
  attendees?: readonly CalendarAttendee[];
  turnRefs: MutableRefObject<Array<HTMLLIElement | null>>;
  s: UiStrings["transcript"];
  onReTranscribe: () => void;
  onOpenSettings: (category?: "speech" | "screen" | "ai" | "templates") => void;
  onTriggerAudioSeek: (ms: number, autoplay: boolean) => void;
  onRenameSpeaker?: (oldName: string, newName: string) => void;
  onSelectScreenshot: (screenshotId: string) => void;
  onNotify?: (message: string, isError?: boolean) => void;
}

export const TranscriptTab = memo(function TranscriptTab({
  conversationId,
  audioBaseUrl,
  turns,
  indexedFilteredTurns,
  recordingStatus,
  canTranscribe,
  query,
  normalizedQuery,
  hasAudio,
  activePlayingOrigIdx,
  highlightedIdx,
  speakerIndexMap,
  screenshotsByTurn,
  attendees = [],
  turnRefs,
  s,
  onReTranscribe,
  onOpenSettings,
  onTriggerAudioSeek,
  onRenameSpeaker,
  onSelectScreenshot,
  onNotify,
}: TranscriptTabProps) {
  const [copiedTurnIdx, setCopiedTurnIdx] = useState<number | null>(null);
  const [people, setPeople] = useState<CalendarAttendee[]>([]);
  const [editingSpeaker, setEditingSpeaker] = useState<{
    turnIndex: number;
    oldName: string;
    draft: string;
  } | null>(null);
  const turnCopiedTimerRef = useRef<number | null>(null);

  useEffect(() => {
    if (!editingSpeaker) return;
    let active = true;
    void Promise.resolve(listPeople())
      .then((list) => {
        if (active && Array.isArray(list)) setPeople(list);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [editingSpeaker !== null]);

  const speakerSuggestions = useMemo(() => {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const item of [...attendees, ...people]) {
      const clean = item.name.trim();
      const key = clean.toLowerCase();
      if (clean && !seen.has(key)) {
        seen.add(key);
        out.push(clean);
      }
    }
    return out;
  }, [attendees, people]);

  useEffect(() => {
    return () => {
      if (turnCopiedTimerRef.current !== null) {
        window.clearTimeout(turnCopiedTimerRef.current);
      }
    };
  }, []);

  const commitSpeakerRename = () => {
    if (!editingSpeaker) return;
    const next = editingSpeaker.draft.trim();
    const prev = editingSpeaker.oldName;
    setEditingSpeaker(null);
    if (next && next !== prev) {
      onRenameSpeaker?.(prev, next);
    }
  };

  if (turns.length === 0) {
    return (
      <div className="transcript-empty">
        <p>{recordingStatus === "recorded" ? s.emptyRecorded : s.emptyNoSpeech}</p>
        <button
          type="button"
          className="btn btn--primary"
          onClick={canTranscribe ? onReTranscribe : () => onOpenSettings("speech")}
        >
          {canTranscribe ? s.transcribeNow : s.setupWhisper}
        </button>
      </div>
    );
  }

  if (indexedFilteredTurns.length === 0) {
    return <p className="transcript-empty">{s.noSearchResults(query)}</p>;
  }

  return (
    <>
    {speakerSuggestions.length > 0 && (
      <datalist id="voxi-speaker-suggestions">
        {speakerSuggestions.map((name) => (
          <option key={name} value={name} />
        ))}
      </datalist>
    )}
    <ol className="transcript-list">
      {indexedFilteredTurns.map(({ turn, origIndex }) => {
        const isActivePlayback = origIndex === activePlayingOrigIdx;
        const itemClasses = [
          highlightedIdx === origIndex ? "is-highlighted" : "",
          isActivePlayback ? "is-playing" : "",
        ]
          .filter(Boolean)
          .join(" ");

        const speakerColorClass =
          turn.track === "microphone"
            ? "turn-speaker--mic"
            : `turn-speaker--sys turn-speaker--sys-${
                (speakerIndexMap.get(turn.speaker) ?? 0) % 4
              }`;

        const turnShots = screenshotsByTurn.get(origIndex);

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
                  onClick={() => onTriggerAudioSeek(turn.start_ms, true)}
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

              {editingSpeaker && editingSpeaker.turnIndex === origIndex ? (
                <>
                  <input
                    type="text"
                    className="turn-speaker-edit"
                    list={speakerSuggestions.length > 0 ? "voxi-speaker-suggestions" : undefined}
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
                  <span className="turn-speaker-hint">{s.renameSpeakerInlineHint}</span>
                </>
              ) : onRenameSpeaker ? (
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
              ) : (
                <strong className={`turn-speaker ${speakerColorClass}`}>
                  {turn.speaker}
                </strong>
              )}

              <button
                type="button"
                className={`turn-copy-btn${copiedTurnIdx === origIndex ? " is-copied" : ""}`}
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
                        setCopiedTurnIdx((cur) => (cur === origIndex ? null : cur));
                      }, 1_400);
                    })
                    .catch(() => {
                      onNotify?.(s.copyFailed, true);
                    });
                }}
              >
                {copiedTurnIdx === origIndex ? <IconCheck /> : <IconCopy />}
              </button>
            </div>
            <p className="turn-text">
              {renderHighlightedText(turn.text, normalizedQuery)}
            </p>
            {turnShots && turnShots.length > 0 && conversationId && (
              <div className="turn-screenshots">
                {turnShots.map((shot) => {
                  const url = screenshotThumbnailUrl(
                    audioBaseUrl,
                    conversationId,
                    shot,
                  );
                  if (!url) return null;
                  return (
                    <button
                      key={shot.id}
                      type="button"
                      className="turn-shot-card"
                      onClick={() => onSelectScreenshot(shot.id)}
                    >
                      <img
                        src={url}
                        alt={shot.caption || shot.window_title || ""}
                        width={160}
                        height={90}
                        loading="lazy"
                      />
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
            )}
          </li>
        );
      })}
    </ol>
    </>
  );
});
