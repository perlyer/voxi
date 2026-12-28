import { useEffect, useRef } from "react";

import { getStrings } from "../i18n";
import { IconClose } from "./icons";
import { useDialogFocusTrap } from "./settingsShared";

export interface WhatsNewModalProps {
  version: string;
  uiLanguage?: string;
  onClose: () => void;
}

export function WhatsNewModal({
  version,
  uiLanguage,
  onClose,
}: WhatsNewModalProps) {
  const strings = getStrings(uiLanguage);
  const s = strings.whatsNew;
  const cardRef = useRef<HTMLDivElement>(null);

  useDialogFocusTrap(cardRef, true);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [onClose]);

  return (
    <div
      className="modal-backdrop"
      role="dialog"
      aria-modal="true"
      aria-label={s.title(version)}
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="modal-card modal-card--whats-new" ref={cardRef}>
        <header className="modal-header">
          <h2>{s.title(version)}</h2>
          <button
            type="button"
            className="modal-close-btn"
            aria-label={strings.settings.closeLabel}
            onClick={onClose}
          >
            <IconClose />
          </button>
        </header>
        <div className="modal-body whats-new-body">
          <ul className="whats-new-list">
            {s.items.map((item) => (
              <li key={item}>{item}</li>
            ))}
          </ul>
        </div>
        <footer className="modal-footer">
          <button
            type="button"
            className="btn btn--primary btn--compact"
            onClick={onClose}
          >
            <span>{s.closeBtn}</span>
          </button>
        </footer>
      </div>
    </div>
  );
}
