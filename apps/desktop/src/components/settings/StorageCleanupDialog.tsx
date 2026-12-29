import type { Dispatch, RefObject, SetStateAction } from "react";
import { createPortal } from "react-dom";

import type { UiStrings } from "../../i18n";
import { formatStorageSize, type StorageItem } from "../../model";
import { IconClose } from "../icons";

export interface StorageCleanupDialogProps {
  cleanupDialogRef: RefObject<HTMLDivElement>;
  cleanupLoading: boolean;
  storageItems: readonly StorageItem[];
  selectedCleanupIds: readonly string[];
  selectedCleanupBytes: number;
  confirmingDelete: boolean;
  setConfirmingDelete: Dispatch<SetStateAction<boolean>>;
  deletingStorage: boolean;
  cleanupError: string | null;
  lang: string;
  s: UiStrings["settings"];
  onClose: () => void;
  toggleCleanupItem: (id: string) => void;
  selectUnusedCleanupItems: () => void;
  performCleanupDelete: () => Promise<void>;
}

export function StorageCleanupDialog({
  cleanupDialogRef,
  cleanupLoading,
  storageItems,
  selectedCleanupIds,
  selectedCleanupBytes,
  confirmingDelete,
  setConfirmingDelete,
  deletingStorage,
  cleanupError,
  lang,
  s,
  onClose,
  toggleCleanupItem,
  selectUnusedCleanupItems,
  performCleanupDelete,
}: StorageCleanupDialogProps) {
  const dialog = (
          <div
            className="cleanup-overlay"
            role="dialog"
            aria-modal="true"
            aria-label={s.cleanupTitle}
            onClick={(e) => {
              if (e.target === e.currentTarget && !deletingStorage) {
                onClose();
              }
            }}
          >
            <div className="cleanup-dialog" ref={cleanupDialogRef}>
              <header className="cleanup-dialog__head">
                <div>
                  <h3>{s.cleanupTitle}</h3>
                  <p className="settings-note">{s.cleanupDesc}</p>
                </div>
                <button
                  type="button"
                  className="modal-close-btn"
                  aria-label={s.closeLabel}
                  disabled={deletingStorage}
                  onClick={() => {
                    onClose();
                  }}
                >
                  <IconClose />
                </button>
              </header>

              <div className="cleanup-dialog__body">
                {cleanupLoading ? (
                  <p className="settings-note">{s.cleanupLoading}</p>
                ) : storageItems.length === 0 ? (
                  <p className="settings-note">{s.cleanupEmpty}</p>
                ) : (
                  <div className="cleanup-list">
                    {storageItems.map((item) => {
                      const checked = selectedCleanupIds.includes(item.id);
                      const kindLabel =
                        s.cleanupKinds[
                          item.kind as keyof typeof s.cleanupKinds
                        ] ?? item.kind;
                      return (
                        <label
                          key={item.id}
                          className={`cleanup-item${checked ? " is-checked" : ""}`}
                        >
                          <input
                            type="checkbox"
                            checked={checked}
                            disabled={deletingStorage}
                            onChange={() => toggleCleanupItem(item.id)}
                          />
                          <div className="cleanup-item__info">
                            <strong>
                              {item.label}
                              {item.active && (
                                <span className="cleanup-badge">
                                  {s.cleanupActiveTag}
                                </span>
                              )}
                            </strong>
                            <span>{kindLabel}</span>
                          </div>
                          <span className="cleanup-item__size">
                            {formatStorageSize(item.bytes, lang)}
                          </span>
                        </label>
                      );
                    })}
                  </div>
                )}

                {cleanupError && (
                  <p className="settings-ai-status is-error">{cleanupError}</p>
                )}

                {confirmingDelete && (
                  <div className="cleanup-confirm" role="alert">
                    <p>
                      {s.cleanupConfirmTitle(
                        selectedCleanupIds.length,
                        formatStorageSize(selectedCleanupBytes, lang),
                      )}
                    </p>
                    <div className="cleanup-confirm__actions">
                      <button
                        type="button"
                        className="btn btn--ghost btn--compact"
                        disabled={deletingStorage}
                        onClick={() => setConfirmingDelete(false)}
                      >
                        {s.cleanupConfirmCancel}
                      </button>
                      <button
                        type="button"
                        className="btn btn--danger btn--compact"
                        disabled={deletingStorage}
                        onClick={() => void performCleanupDelete()}
                      >
                        {s.cleanupConfirmApply}
                      </button>
                    </div>
                  </div>
                )}
              </div>

              <footer className="cleanup-dialog__foot">
                {storageItems.some((i) => !i.active) ? (
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    disabled={cleanupLoading || deletingStorage}
                    onClick={selectUnusedCleanupItems}
                  >
                    {s.cleanupSelectUnused}
                  </button>
                ) : (
                  <span />
                )}
                {!confirmingDelete && (
                  <button
                    type="button"
                    className="btn btn--danger btn--compact"
                    disabled={
                      cleanupLoading ||
                      deletingStorage ||
                      selectedCleanupIds.length === 0
                    }
                    onClick={() => setConfirmingDelete(true)}
                  >
                    {s.cleanupDeleteBtn(
                      formatStorageSize(selectedCleanupBytes, lang),
                    )}
                  </button>
                )}
              </footer>
            </div>
          </div>
  );

  return typeof document !== "undefined" ? createPortal(dialog, document.body) : dialog;
}
