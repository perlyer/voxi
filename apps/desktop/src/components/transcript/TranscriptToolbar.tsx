import type { RefObject } from "react";

import type { PendingAction } from "../../hooks/useDesktopState";
import { handleTabListKeyDown } from "../../hooks/useTabListKeys";
import type { UiStrings } from "../../i18n";
import type { AnalysisV1, ResultPathKind } from "../../model";
import { CopyPathMenu } from "../CopyPathMenu";
import {
  IconCamera,
  IconCheck,
  IconClose,
  IconCopy,
  IconRefresh,
  IconSearch,
  IconSparkles,
} from "../icons";
import { IconFinder, IconFollow } from "./helpers";

export interface TranscriptHeaderProps {
  draftTitle: string;
  setDraftTitle: (value: string) => void;
  recordingTitle: string | null;
  titleDirty: boolean;
  saveTitle: () => void;
  titleEscapeRef: { current: boolean };
  pending: PendingAction;
  turnsCount: number;
  canTranscribe: boolean;
  copied: boolean;
  pathCopyFlashKey: number;
  hasAnalysis: boolean;
  retranscribeLabel: string;
  uiLanguage?: string;
  s: UiStrings["transcript"];
  onReTranscribe: () => void;
  onOpenSettings: (category?: "speech" | "screen" | "ai" | "templates") => void;
  onCopy: () => void;
  onCopyPath: (kind: ResultPathKind) => void;
  onOpenFolder: () => void;
}

export function TranscriptHeader({
  draftTitle,
  setDraftTitle,
  recordingTitle,
  titleDirty,
  saveTitle,
  titleEscapeRef,
  pending,
  turnsCount,
  canTranscribe,
  copied,
  pathCopyFlashKey,
  hasAnalysis,
  retranscribeLabel,
  uiLanguage,
  s,
  onReTranscribe,
  onOpenSettings,
  onCopy,
  onCopyPath,
  onOpenFolder,
}: TranscriptHeaderProps) {
  return (
    <header className="transcript-header">
      <div className="transcript-title-row">
        <h1 className="sr-only">{recordingTitle || s.titlePlaceholder}</h1>
        <input
          className="transcript-title"
          aria-label={s.titlePlaceholder}
          placeholder={s.titlePlaceholder}
          value={draftTitle}
          onChange={(event) =>
            setDraftTitle(Array.from(event.currentTarget.value).slice(0, 200).join(""))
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
          className={`transcript-icon-btn${pending === "re_transcribe" ? " is-spinning" : ""}`}
          aria-label={retranscribeLabel}
          data-tooltip={
            canTranscribe ? s.reTranscribeTooltipReady : s.reTranscribeTooltipSetup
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
          disabled={pending === "copy" || turnsCount === 0}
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
          hasAnalysis={hasAnalysis}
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
  );
}

export interface TranscriptTabsAndSearchProps {
  showTabs: boolean;
  activeTab: "transcript" | "analysis" | "memo" | "visuals";
  setActiveTab: (tab: "transcript" | "analysis" | "memo" | "visuals") => void;
  turnsCount: number;
  notesCount: number;
  hasUserNotes?: boolean;
  analysis: AnalysisV1 | null;
  promotedCount: number;
  onAskAboutCall?: () => void;
  searchInputRef?: RefObject<HTMLInputElement>;
  query: string;
  setQuery: (value: string) => void;
  normalizedQuery: string;
  filteredCount: number;
  showInlineScreenshots: boolean;
  onToggleInlineScreenshots: () => void;
  hasAudio: boolean;
  followPlayback: boolean;
  onToggleFollowPlayback: () => void;
  distinctSpeakers: ReadonlyArray<{ speaker: string; track: "microphone" | "system" }>;
  speakerFilter: string | null;
  setSpeakerFilter: (value: string | null | ((cur: string | null) => string | null)) => void;
  speakerIndexMap: ReadonlyMap<string, number>;
  s: UiStrings["transcript"];
}

export function TranscriptTabsAndSearch({
  showTabs,
  activeTab,
  setActiveTab,
  turnsCount,
  notesCount,
  hasUserNotes = false,
  analysis,
  promotedCount,
  onAskAboutCall,
  searchInputRef,
  query,
  setQuery,
  normalizedQuery,
  filteredCount,
  showInlineScreenshots,
  onToggleInlineScreenshots,
  hasAudio,
  followPlayback,
  onToggleFollowPlayback,
  distinctSpeakers,
  speakerFilter,
  setSpeakerFilter,
  speakerIndexMap,
  s,
}: TranscriptTabsAndSearchProps) {
  return (
    <>
      {showTabs && (
        <div className="transcript-tabs-bar">
          <div
            className="transcript-tabs"
            role="tablist"
            aria-label={s.screenLabel}
            onKeyDown={(e) => handleTabListKeyDown(e)}
          >
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "transcript"}
              className={`transcript-tab${activeTab === "transcript" ? " is-active" : ""}`}
              onClick={() => setActiveTab("transcript")}
            >
              <span>
                {s.tabTranscript} ({turnsCount})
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
                  {notesCount > 0 ? `${s.tabAnalysis} (${notesCount})` : s.tabAnalysis}
                </span>
                {(analysis !== null || notesCount > 0) && (
                  <span className="transcript-tab__dot" aria-hidden="true" />
                )}
              </span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeTab === "memo"}
              className={`transcript-tab${activeTab === "memo" ? " is-active" : ""}`}
              onClick={() => setActiveTab("memo")}
            >
              <span className="transcript-tab__inner">
                <span>{s.tabMemo}</span>
                {hasUserNotes && (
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
                  {s.tabVisuals} ({promotedCount})
                </span>
              </span>
            </button>
          </div>
          {turnsCount > 0 && onAskAboutCall && (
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

      {activeTab === "transcript" && turnsCount > 0 && (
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
                    {s.searchCount(filteredCount, turnsCount)}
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
            {promotedCount > 0 && (
              <button
                type="button"
                aria-pressed={showInlineScreenshots}
                aria-label={s.visualsInlineToggle}
                data-tooltip={s.visualsInlineToggle}
                className={`transcript-icon-btn transcript-toggle-icon${
                  showInlineScreenshots ? " is-active" : ""
                }`}
                onClick={onToggleInlineScreenshots}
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
                onClick={onToggleFollowPlayback}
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
                      setSpeakerFilter((cur) => (cur === item.speaker ? null : item.speaker))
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
    </>
  );
}
