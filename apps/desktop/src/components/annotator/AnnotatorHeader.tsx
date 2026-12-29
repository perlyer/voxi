import type { MutableRefObject } from "react";

import type { UiStrings } from "../../i18n";
import { formatMmSs, type ScreenshotEntry, type ScreenshotStatus } from "../../model";
import {
  IconClose,
  IconCopy,
  IconPen,
  IconPlay,
  IconSparkles,
  IconTrash,
} from "../icons";

export interface AnnotatorHeaderProps {
  screenshot: ScreenshotEntry;
  navList: readonly ScreenshotEntry[] | null;
  currentIndex: number;
  quickMode: boolean;
  markupOpen: boolean;
  aiEnabled: boolean;
  describing: boolean;
  armedDelete: boolean;
  confirmDiscard: boolean;
  saveError: boolean;
  saving: boolean;
  s: UiStrings["transcript"];
  onToggleMarkup: () => void;
  onJumpToAudio?: (ms: number) => void;
  onCopyImage?: () => void;
  onDescribeAi?: () => void;
  onSetStatus?: (screenshotId: string, status: ScreenshotStatus) => void;
  onDeleteClick?: () => void;
  onRequestClose: () => void;
  onCancelDiscard: () => void;
  onConfirmDiscard: () => void;
  onSaveAndClose: () => void;
  setArmedDelete?: (v: boolean) => void;
  isDirtyRef?: MutableRefObject<boolean>;
}

export function AnnotatorHeader({
  screenshot,
  navList,
  currentIndex,
  quickMode,
  markupOpen,
  aiEnabled,
  describing,
  armedDelete,
  confirmDiscard,
  saveError,
  saving,
  s,
  onToggleMarkup,
  onJumpToAudio,
  onCopyImage,
  onDescribeAi,
  onSetStatus,
  onDeleteClick,
  onRequestClose,
  onCancelDiscard,
  onConfirmDiscard,
  onSaveAndClose,
}: AnnotatorHeaderProps) {
  const titleText = [screenshot.app_name, screenshot.window_title]
    .filter(Boolean)
    .join(" — ");

  return (
    <>
      <header className="annotator-head">
        <div className="annotator-head__meta">
          {navList && currentIndex >= 0 && (
            <span className="annotator-counter">
              {currentIndex + 1} / {navList.length}
            </span>
          )}
          <span className="annotator-ts">{formatMmSs(screenshot.timestamp_ms)}</span>
          {titleText && (
            <span className="annotator-win" title={titleText}>
              {titleText}
            </span>
          )}
        </div>
        <div className="annotator-head__actions">
          {!quickMode && (
            <button
              type="button"
              className={`btn btn--compact ${markupOpen ? "btn--primary" : "btn--ghost"}`}
              aria-pressed={markupOpen}
              onClick={onToggleMarkup}
            >
              <IconPen />
              <span>{s.annotatorMarkupToggle}</span>
            </button>
          )}
          {onJumpToAudio && !quickMode && (
            <button
              type="button"
              className="btn btn--ghost annotator-icon-btn"
              aria-label={s.annotatorJumpAudio}
              title={s.annotatorJumpAudio}
              onClick={() => onJumpToAudio(screenshot.timestamp_ms)}
            >
              <IconPlay />
            </button>
          )}
          {onCopyImage && !quickMode && (
            <button
              type="button"
              className="btn btn--ghost annotator-icon-btn"
              aria-label={s.annotatorCopyImage}
              title={s.annotatorCopyImage}
              onClick={onCopyImage}
            >
              <IconCopy />
            </button>
          )}
          {aiEnabled && onDescribeAi && !quickMode && (
            <button
              type="button"
              className="btn btn--ghost annotator-icon-btn"
              aria-label={describing ? s.annotatorDescribingAi : s.annotatorDescribeAi}
              title={describing ? s.annotatorDescribingAi : s.annotatorDescribeAi}
              disabled={describing}
              onClick={onDescribeAi}
            >
              <IconSparkles />
            </button>
          )}
          {onSetStatus && !quickMode && (
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={() =>
                onSetStatus(
                  screenshot.id,
                  screenshot.status === "promoted" ? "filmstrip" : "promoted",
                )
              }
            >
              <span>
                {screenshot.status === "promoted" ? s.visualsDismiss : s.visualsPromote}
              </span>
            </button>
          )}
          {onDeleteClick && !quickMode && (
            <button
              type="button"
              className={`btn ${
                armedDelete
                  ? "btn--compact btn--danger-inline"
                  : "btn--ghost btn--danger-subtle annotator-icon-btn"
              }`}
              title={s.visualsDelete}
              aria-label={armedDelete ? s.visualsDeleteConfirm : s.visualsDelete}
              onClick={onDeleteClick}
            >
              <IconTrash />
              {armedDelete && <span>{s.visualsDeleteConfirm}</span>}
            </button>
          )}
          <button
            type="button"
            className="modal-close-btn annotator-close-btn"
            aria-label={s.annotatorClose}
            title={s.annotatorClose}
            onClick={onRequestClose}
          >
            <IconClose />
          </button>
        </div>
      </header>

      {confirmDiscard && (
        <div className="annotator-confirm-bar" role="alert">
          <span>{s.annotatorDiscardPrompt}</span>
          <div className="annotator-confirm-bar__btns">
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={onCancelDiscard}
            >
              <span>{s.annotatorDiscardCancel}</span>
            </button>
            <button
              type="button"
              className="btn btn--danger-inline btn--compact"
              onClick={onConfirmDiscard}
            >
              <span>{s.annotatorDiscardConfirm}</span>
            </button>
            <button
              type="button"
              className="btn btn--primary btn--compact"
              disabled={saving}
              onClick={onSaveAndClose}
            >
              <span>{s.annotatorSave}</span>
            </button>
          </div>
        </div>
      )}

      {saveError && (
        <div className="annotator-error-bar" role="alert">
          <span>{s.annotatorSaveError}</span>
        </div>
      )}
    </>
  );
}
