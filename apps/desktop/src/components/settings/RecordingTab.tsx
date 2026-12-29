import type { Dispatch, SetStateAction } from "react";

import type { UiStrings } from "../../i18n";
import type {
  AppSettings,
  AudioInputDevice,
  DesktopViewState,
} from "../../model";
import { SelectMenu } from "../SelectMenu";
import { MicSelectors } from "../settingsShared";

export interface RecordingTabProps {
  view: DesktopViewState;
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  audioInputs: AudioInputDevice[];
  activeMicIsBluetooth: boolean;
  s: UiStrings["settings"];
}

export function RecordingTab({
  view,
  draft,
  setDraft,
  audioInputs,
  activeMicIsBluetooth,
  s,
}: RecordingTabProps) {
  return (
    <>
      {audioInputs.length > 0 && (
        <section className="settings-card">
          <h3>{s.micHeading}</h3>
          <MicSelectors
            audioInputs={audioInputs}
            platform={view.engine.platform}
            preferredMicrophone={draft.preferred_microphone}
            clamshellMicrophone={draft.clamshell_microphone}
            preferredLabel={s.micPreferredLabel}
            clamshellLabel={s.micClamshellLabel}
            systemDefaultLabel={s.micSystemDefault}
            bluetoothWarning={s.micBluetoothWarning}
            showBluetoothWarning={activeMicIsBluetooth}
            onChangePreferred={(val) =>
              setDraft({ ...draft, preferred_microphone: val })
            }
            onChangeClamshell={(val) =>
              setDraft({ ...draft, clamshell_microphone: val })
            }
          />
        </section>
      )}

      <section className="settings-card">
        <h3>{s.paramsHeading}</h3>
        <div className="settings-toggle-list">
          <label className="settings-toggle">
            <span>
              <strong>{s.dedupEchoLabel}</strong>
              <small>{s.dedupEchoHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.deduplicate_echo ?? true}
              onChange={(e) =>
                setDraft({ ...draft, deduplicate_echo: e.target.checked })
              }
            />
          </label>

          <label className="settings-toggle">
            <span>
              <strong>{s.echoDspLabel}</strong>
              <small>{s.echoDspHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.echo_cancellation_dsp ?? false}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  echo_cancellation_dsp: e.target.checked,
                })
              }
            />
          </label>

          <label className="settings-toggle">
            <span>
              <strong>{s.audioFeedbackLabel}</strong>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.audio_feedback_enabled ?? true}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  audio_feedback_enabled: e.target.checked,
                })
              }
            />
          </label>
        </div>
      </section>

      <section className="settings-card">
        <h3>{s.callDetectHeading}</h3>
        <div className="settings-toggle-list">
          <label className="settings-toggle">
            <span>
              <strong>{s.callDetectEnabledLabel}</strong>
              <small>{s.callDetectEnabledHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              checked={draft.call_detection_enabled ?? true}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  call_detection_enabled: e.target.checked,
                })
              }
            />
          </label>

          <label className="settings-toggle">
            <span>
              <strong>{s.callDetectAutoStartLabel}</strong>
              <small>{s.callDetectAutoStartHint}</small>
            </span>
            <input
              type="checkbox"
              className="settings-switch"
              disabled={!(draft.call_detection_enabled ?? true)}
              checked={draft.call_detection_auto_start ?? false}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  call_detection_auto_start: e.target.checked,
                })
              }
            />
          </label>
        </div>

        <div className="settings-field">
          <span>{s.silenceStopLabel}</span>
          <SelectMenu
            ariaLabel={s.silenceStopLabel}
            value={String(draft.silence_auto_stop_minutes ?? 0)}
            options={[
              { value: "0", label: s.silenceStopOff },
              { value: "3", label: s.silenceStopMinutes(3) },
              { value: "5", label: s.silenceStopMinutes(5) },
              { value: "10", label: s.silenceStopMinutes(10) },
            ]}
            onChange={(val) =>
              setDraft({
                ...draft,
                silence_auto_stop_minutes: Number(val),
              })
            }
          />
        </div>

        <div className="settings-field">
          <span>{s.callDetectIgnoredLabel}</span>
          {(draft.call_detection_ignored_apps ?? []).length === 0 ? (
            <p className="settings-note">{s.callDetectIgnoredEmpty}</p>
          ) : (
            <div className="settings-row">
              {(draft.call_detection_ignored_apps ?? []).map((appName) => (
                <button
                  key={appName}
                  type="button"
                  className="pill-btn pill-btn--sm"
                  onClick={() =>
                    setDraft({
                      ...draft,
                      call_detection_ignored_apps: (
                        draft.call_detection_ignored_apps ?? []
                      ).filter((a) => a !== appName),
                    })
                  }
                >
                  <span>{appName} ×</span>
                </button>
              ))}
            </div>
          )}
        </div>
      </section>
    </>
  );
}
