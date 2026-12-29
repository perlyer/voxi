import type { ModelInfo } from "../model";
import { IconCheck } from "./icons";

export interface AsrModelCardProps {
  model: ModelInfo;
  summary: string;
  sizeUnitLabel: string;
  installed: boolean;
  selected: boolean;
  activeLabel: string;
  useLabel: string;
  downloadLabel: string;
  downloadingLabel: string;
  cancelLabel?: string;
  isDownloadingThis: boolean;
  downloadDisabled: boolean;
  downloadPercent: number;
  selectVariant?: "ghost" | "secondary";
  downloadVariant?: "primary" | "secondary";
  onSelect: () => void;
  onDownload: () => void;
  onCancelDownload?: () => void;
}

/** Shared ASR model catalog card rendered in both OnboardingView and SettingsModal. */
export function AsrModelCard({
  model,
  summary,
  sizeUnitLabel,
  installed,
  selected,
  activeLabel,
  useLabel,
  downloadLabel,
  downloadingLabel,
  cancelLabel,
  isDownloadingThis,
  downloadDisabled,
  downloadPercent,
  selectVariant = "ghost",
  downloadVariant = "primary",
  onSelect,
  onDownload,
  onCancelDownload,
}: AsrModelCardProps) {
  return (
    <div className={`model-card ${selected ? "is-selected" : ""}`}>
      <div className="model-card__info">
        <strong className="model-card__title">
          <span>{model.name}</span>
          <span className="model-size-badge">
            {model.sizeMb} {sizeUnitLabel}
          </span>
          {model.badge && <span className="model-tag">{model.badge}</span>}
        </strong>
        <span className="model-card__desc">{summary}</span>
      </div>
      <div className="model-card__actions">
        {installed ? (
          selected ? (
            <span className="model-active-badge">
              <IconCheck />
              <span>{activeLabel}</span>
            </span>
          ) : (
            <button
              type="button"
              className={`btn btn--${selectVariant} btn--compact model-select-btn`}
              onClick={onSelect}
            >
              <span>{useLabel}</span>
            </button>
          )
        ) : isDownloadingThis && onCancelDownload && cancelLabel ? (
          <div className="model-downloading-actions">
            <span className="model-downloading-label">
              {downloadingLabel}
              {downloadPercent > 0 ? ` ${downloadPercent}%` : ""}
            </span>
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={onCancelDownload}
            >
              {cancelLabel}
            </button>
          </div>
        ) : (
          <button
            type="button"
            className={`btn btn--${downloadVariant} btn--compact`}
            disabled={downloadDisabled}
            onClick={onDownload}
          >
            <span>
              {isDownloadingThis
                ? `${downloadingLabel}${downloadPercent > 0 ? ` ${downloadPercent}%` : ""}`
                : downloadLabel}
            </span>
          </button>
        )}
      </div>
    </div>
  );
}
