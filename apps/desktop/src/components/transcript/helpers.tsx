import type { ReactNode, RefObject } from "react";

import type { PendingAction } from "../../hooks/useDesktopState";
import type { UiStrings } from "../../i18n";
import {
  formatMmSs,
  type AiProjectRule,
  type AiSettings,
  type AiTemplate,
  type AnalysisNoteV1,
  type AnalysisPreset,
  type AnalysisV1,
  type AnnotationsV1,
  type AudioTracksAvailability,
  type CalendarAttendee,
  type ResultPathKind,
  type ScreenshotEntry,
  type ScreenshotStatus,
  type TranscriptTurn,
} from "../../model";
import { IconSparkles, IconTrash } from "../icons";

export interface TranscriptViewProps {
  conversationId: string | null;
  audioBaseUrl: string | null;
  turns: readonly TranscriptTurn[];
  analysis: AnalysisV1 | null;
  notes?: readonly AnalysisNoteV1[];
  userNotes?: string;
  attendees?: readonly CalendarAttendee[];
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
  initialTab?: "transcript" | "analysis" | "memo" | "visuals";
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
  onUpdateUserNotes?: (markdown: string) => Promise<boolean> | void;
  onEnhanceUserNotes?: () => void;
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

export function formatLegacyAnalysisMarkdown(
  analysis: AnalysisV1,
  s: UiStrings["transcript"],
): string {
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
}

export function AnalysisLoader({
  aiModel,
  analysisStage,
  s,
  onCancelAnalyze,
}: {
  aiModel?: string;
  analysisStage: string | null;
  s: UiStrings["transcript"];
  onCancelAnalyze?: () => void;
}) {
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
          {aiModel && <span className="analysis-loader__pill">{aiModel}</span>}
          {analysisStage && (
            <span className="analysis-loader__pill is-stage" role="status">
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
            progressPercent === null ? " processing-progress__fill--indeterminate" : ""
          }`}
          style={
            progressPercent !== null ? { width: `${progressPercent}%` } : undefined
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

export function findTurnIndexForTimestamp(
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

export function renderHighlightedText(text: string, normalizedQuery: string): ReactNode {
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

export function IconFinder() {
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

export function IconFollow() {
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

export function ScreenshotDeleteButton({
  armed,
  deleteLabel,
  confirmLabel,
  onClick,
}: {
  armed: boolean;
  deleteLabel: string;
  confirmLabel: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className={`btn btn--compact ${
        armed ? "btn--danger-inline" : "btn--ghost btn--danger-subtle"
      }`}
      title={deleteLabel}
      aria-label={armed ? confirmLabel : deleteLabel}
      onClick={onClick}
    >
      <IconTrash />
      {armed && <span>{confirmLabel}</span>}
    </button>
  );
}
