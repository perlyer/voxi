import type { Dispatch, SetStateAction } from "react";

import { openExternalUrl } from "../../api";
import type { UiStrings } from "../../i18n";
import type {
  AppSettings,
  DesktopViewState,
  UpdateCheckResult,
} from "../../model";
import { IconTrash } from "../icons";
import { SelectMenu } from "../SelectMenu";

export interface SystemTabProps {
  view: DesktopViewState;
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  updateInfo: UpdateCheckResult | null;
  checkingUpdates: boolean;
  installingUpdate: boolean;
  updateRestarting: boolean;
  updateBlockedBySession: boolean;
  updateError: string | null;
  runUpdateCheck: () => Promise<void>;
  runInstallUpdate: () => Promise<void>;
  onCheckPreflight: () => void;
  onCopyDiagnostics: () => void;
  openCleanupDialog: () => Promise<void>;
  s: UiStrings["settings"];
}

export function SystemTab({
  view,
  draft,
  setDraft,
  updateInfo,
  checkingUpdates,
  installingUpdate,
  updateRestarting,
  updateBlockedBySession,
  updateError,
  runUpdateCheck,
  runInstallUpdate,
  onCheckPreflight,
  onCopyDiagnostics,
  openCleanupDialog,
  s,
}: SystemTabProps) {
  return (
    <>
      <section className="settings-card">
        <div className="settings-card__head">
          <div>
            <h3>{s.updatesHeading}</h3>
            <p className="settings-note">{s.updatesDesc}</p>
          </div>
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            disabled={checkingUpdates}
            onClick={() => void runUpdateCheck()}
          >
            <span>{checkingUpdates ? s.checkingUpdates : s.checkUpdatesBtn}</span>
          </button>
        </div>

        <div className="settings-toggle-list">
          <label className="settings-toggle">
            <span>
              <strong>{s.autoCheckUpdatesLabel}</strong>
              <small>{s.autoCheckUpdatesHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.auto_check_updates ?? true}
              onChange={(e) =>
                setDraft((prev) => ({
                  ...prev,
                  auto_check_updates: e.target.checked,
                  ...(e.target.checked ? {} : { auto_install_updates: false }),
                }))
              }
            />
          </label>

          <label className="settings-toggle">
            <span>
              <strong>{s.autoInstallUpdatesLabel}</strong>
              <small>{s.autoInstallUpdatesHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              disabled={!(draft.auto_check_updates ?? true)}
              checked={
                (draft.auto_check_updates ?? true) &&
                (draft.auto_install_updates ?? false)
              }
              onChange={(e) =>
                setDraft((prev) => ({
                  ...prev,
                  auto_install_updates: e.target.checked,
                }))
              }
            />
          </label>
        </div>

        {updateError !== null && (
          <p className="settings-ai-status is-error">{updateError}</p>
        )}

        {updateInfo !== null && updateInfo.error && (
          <p className="settings-ai-status is-error">{updateInfo.error}</p>
        )}

        {updateInfo !== null && !updateInfo.error && (
          <div
            className={`settings-ai-status ${
              updateInfo.update_available ? "is-warn" : "is-ok"
            }`}
          >
            <div className="settings-update-row">
              <span>
                {updateInfo.update_available && updateInfo.latest_version
                  ? s.updateAvailable(updateInfo.latest_version)
                  : s.upToDate(
                      updateInfo.latest_version ?? updateInfo.current_version,
                    )}
              </span>
              <div className="settings-update-actions">
                {updateInfo.update_available &&
                  updateInfo.can_auto_install &&
                  updateInfo.download_url &&
                  updateInfo.asset_name && (
                    <button
                      type="button"
                      className="btn btn--primary btn--compact"
                      disabled={
                        installingUpdate ||
                        updateRestarting ||
                        updateBlockedBySession
                      }
                      onClick={() => void runInstallUpdate()}
                    >
                      <span>
                        {updateRestarting
                          ? s.restartingForUpdate
                          : installingUpdate
                            ? s.installingUpdate
                            : s.installUpdateBtn}
                      </span>
                    </button>
                  )}
                {updateInfo.release_url && (
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    onClick={() =>
                      void Promise.resolve(
                        openExternalUrl(updateInfo.release_url),
                      ).catch(() => {})
                    }
                  >
                    <span>{s.openReleaseBtn}</span>
                  </button>
                )}
              </div>
            </div>
            {updateInfo.update_available &&
              updateInfo.can_auto_install &&
              updateBlockedBySession && (
                <p className="settings-note">{s.updateBusyHint}</p>
              )}
            {updateRestarting && (
              <p className="settings-ai-status is-ok">
                {s.restartingForUpdate}
              </p>
            )}
          </div>
        )}
      </section>

      <section className="settings-card">
        <div className="settings-card__head">
          <div>
            <h3>{s.cleanupSystemHeading}</h3>
            <p className="settings-note">{s.cleanupSystemDesc}</p>
          </div>
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            onClick={() => void openCleanupDialog()}
          >
            <IconTrash />
            <span>{s.cleanupSystemBtn}</span>
          </button>
        </div>
        <div className="settings-field">
          <span>{s.retentionLabel}</span>
          <SelectMenu
            ariaLabel={s.retentionLabel}
            value={draft.retention_days ? String(draft.retention_days) : ""}
            options={[
              { value: "", label: s.retentionNever },
              { value: "30", label: s.retentionDays(30) },
              { value: "90", label: s.retentionDays(90) },
              { value: "180", label: s.retentionDays(180) },
            ]}
            onChange={(val) =>
              setDraft((prev) => ({
                ...prev,
                retention_days: val ? Number(val) : null,
              }))
            }
          />
        </div>
      </section>

      <section className="settings-card">
        <div className="settings-card__head">
          <div>
            <h3>{s.envHeading}</h3>
            <p className="settings-note">{s.envDesc}</p>
          </div>
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            onClick={onCheckPreflight}
          >
            <span>{s.checkEnv}</span>
          </button>
        </div>

        {view.engine.preflight_issues.length === 0 ? (
          <p className="settings-ai-status is-ok">{s.envAllGood}</p>
        ) : (
          view.engine.preflight_issues.map((issue) => (
            <p
              key={issue.id}
              className={`settings-issue ${issue.fatal ? "is-fatal" : ""}`}
            >
              {issue.message}
            </p>
          ))
        )}
      </section>

      <section className="settings-card">
        <div className="settings-card__head">
          <div>
            <h3>{s.diagnosticsHeading}</h3>
            <p className="settings-note">{s.diagnosticsDesc}</p>
          </div>
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            title={s.diagnosticsTitle}
            onClick={onCopyDiagnostics}
          >
            <span>{s.diagnostics}</span>
          </button>
        </div>
      </section>
    </>
  );
}
