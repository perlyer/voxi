import { getStrings } from "../i18n";
import { Toast } from "./Toast";

export interface FailureViewProps {
  message: string;
  uiLanguage?: string;
  onNewRecording: () => void;
  onOpenSettings: () => void;
  pending: boolean;
}

export function FailureView({
  message,
  uiLanguage,
  onNewRecording,
  onOpenSettings,
  pending,
}: FailureViewProps) {
  const s = getStrings(uiLanguage).failure;

  return (
    <section className="screen screen--center" aria-label={s.screenLabel}>
      <h1 className="meta-label">{s.label}</h1>
      <Toast tone="error" message={message} />
      <div className="actions">
        <button
          type="button"
          className="btn btn--primary"
          onClick={() => onNewRecording()}
          disabled={pending}
        >
          {s.newRecording}
        </button>
        <button
          type="button"
          className="btn btn--ghost"
          onClick={() => onOpenSettings()}
        >
          {s.settings}
        </button>
      </div>
    </section>
  );
}
