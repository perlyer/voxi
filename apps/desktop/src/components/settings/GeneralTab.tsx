import type { Dispatch, SetStateAction } from "react";

import type { UiStrings } from "../../i18n";
import type { AppSettings } from "../../model";

export interface GeneralTabProps {
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  onOpenOnboarding?: () => void;
  onClose: () => void;
  s: UiStrings["settings"];
}

export function GeneralTab({
  draft,
  setDraft,
  onOpenOnboarding,
  onClose,
  s,
}: GeneralTabProps) {
  return (
    <>
      <section className="settings-card">
        <h3>{s.generalHeading}</h3>
        <div className="settings-field">
          <span>{s.uiLanguageLabel}</span>
          <div className="settings-row">
            <button
              type="button"
              className={`btn btn--compact ${
                draft.ui_language === "ru" ? "btn--primary" : "btn--ghost"
              }`}
              onClick={() => setDraft({ ...draft, ui_language: "ru" })}
            >
              <span>Русский</span>
            </button>
            <button
              type="button"
              className={`btn btn--compact ${
                draft.ui_language === "en" ? "btn--primary" : "btn--ghost"
              }`}
              onClick={() => setDraft({ ...draft, ui_language: "en" })}
            >
              <span>English</span>
            </button>
          </div>
        </div>
        <div className="settings-toggle-list">
          <label className="settings-toggle">
            <span>
              <strong>{s.autostartLabel}</strong>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.autostart_enabled ?? false}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  autostart_enabled: e.target.checked,
                })
              }
            />
          </label>

          <label className="settings-toggle">
            <span>
              <strong>{s.startHiddenLabel}</strong>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.start_hidden ?? false}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  start_hidden: e.target.checked,
                })
              }
            />
          </label>

          <label className="settings-toggle">
            <span>
              <strong>{s.trayMemorySaverLabel}</strong>
              <small>{s.trayMemorySaverHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.tray_memory_saver ?? false}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  tray_memory_saver: e.target.checked,
                })
              }
            />
          </label>

          <label className="settings-toggle">
            <span>
              <strong>{s.whatsNewToggleLabel}</strong>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.show_whats_new_on_update ?? true}
              onChange={(e) =>
                setDraft((prev) => ({
                  ...prev,
                  show_whats_new_on_update: e.target.checked,
                }))
              }
            />
          </label>
        </div>
      </section>

      {onOpenOnboarding && (
        <section className="settings-card">
          <div className="settings-card__head">
            <div>
              <h3>{s.setupWizardHeading}</h3>
              <p className="settings-note">{s.setupWizardDesc}</p>
            </div>
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={() => {
                onClose();
                onOpenOnboarding();
              }}
            >
              <span>{s.setupWizard}</span>
            </button>
          </div>
        </section>
      )}
    </>
  );
}
