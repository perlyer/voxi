import { getStrings } from "../i18n";
import {
  engineBadgeLabel,
  isActiveEngineReady,
  type DesktopViewState,
} from "../model";
import { BrandMark } from "./BrandMark";
import {
  IconChevronRight,
  IconCpu,
  IconMic,
  IconOpenAi,
  IconRecordDot,
  IconSber,
  IconSettings,
  IconUpload,
} from "./icons";

export interface ReadyViewProps {
  view: DesktopViewState;
  pending: boolean;
  defaultMicrophone?: string | null;
  onStart: () => void;
  onImportAudio?: () => void;
  onOpenSettings: () => void;
  onOpenOnboarding?: () => void;
}

export function ReadyView({
  view,
  pending,
  defaultMicrophone = null,
  onStart,
  onImportAudio,
  onOpenSettings,
  onOpenOnboarding,
}: ReadyViewProps) {
  const readyForAsr = isActiveEngineReady(view);
  const s = getStrings(view.settings.ui_language).ready;

  return (
    <section className="screen screen--center screen--ready" aria-label={s.screenLabel}>
      <div className="brand-lockup brand-lockup--hero">
        <BrandMark
          className="brand-mark brand-mark--hero"
          variant="wide"
          mood="idle"
        />
        <h1 className="brand brand--hero">Voxi</h1>
      </div>

      <button
        type="button"
        className={`engine-pill ${readyForAsr ? "is-ready" : "is-setup"}`}
        onClick={onOpenSettings}
        title={getStrings(view.settings.ui_language).sidebar.settingsTooltip}
      >
        <span className="engine-pill__icon" aria-hidden="true">
          {(view.settings.asr_engine ?? "universal") === "universal" ? (
            <IconCpu />
          ) : view.settings.asr_engine === "giga_am" ? (
            <IconSber />
          ) : (
            <IconOpenAi />
          )}
        </span>
        <span>{engineBadgeLabel(view)}</span>
        <span className="engine-pill__chevron" aria-hidden="true">
          <IconChevronRight />
        </span>
      </button>

      <p className="hero-copy">{s.subtitle}</p>

      {defaultMicrophone && (
        <p className="ready-mic-pill" title={defaultMicrophone}>
          <span aria-hidden="true">
            <IconMic />
          </span>
          <span>{s.activeMicLabel(defaultMicrophone)}</span>
        </p>
      )}

      {!readyForAsr && (
        <p className="ready-hint">
          {s.setupHintPrefix}
          <button
            type="button"
            className="inline-link"
            onClick={onOpenSettings}
          >
            {s.setupHintLink}
          </button>
          .
        </p>
      )}

      <div className="actions">
        <button
          type="button"
          className="btn btn--primary btn--with-icon"
          onClick={onStart}
          disabled={pending}
        >
          <span className="btn__icon btn__icon--rec" aria-hidden="true">
            <IconRecordDot />
          </span>
          <span>{s.startRecording}</span>
        </button>
        {onImportAudio && (
          <button
            type="button"
            className="btn btn--ghost btn--with-icon"
            onClick={onImportAudio}
            disabled={pending}
          >
            <span className="btn__icon" aria-hidden="true">
              <IconUpload />
            </span>
            <span>{s.importAudio}</span>
          </button>
        )}
        <button
          type="button"
          className="btn btn--ghost btn--with-icon"
          onClick={onOpenSettings}
        >
          <span className="btn__icon" aria-hidden="true">
            <IconSettings />
          </span>
          <span>{s.settings}</span>
        </button>
      </div>

      {onOpenOnboarding && (
        <button
          type="button"
          className="inline-link ready-wizard-btn"
          onClick={onOpenOnboarding}
        >
          <span>{s.setupWizard}</span>
        </button>
      )}
    </section>
  );
}
