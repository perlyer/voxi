import type { AudioInputDevice } from "../model";
import { SelectMenu } from "./SelectMenu";

export function sherpaEstimatedSizeMb(platform: string): number {
  if (platform === "windows") return 30;
  if (platform === "linux") return 27;
  return 20;
}

export interface MicSelectorsProps {
  audioInputs: readonly AudioInputDevice[];
  platform: string;
  preferredMicrophone: string | null | undefined;
  clamshellMicrophone: string | null | undefined;
  preferredLabel: string;
  clamshellLabel: string;
  systemDefaultLabel: string;
  bluetoothWarning: string;
  showBluetoothWarning: boolean;
  onChangePreferred: (val: string | null) => void;
  onChangeClamshell: (val: string | null) => void;
}

export function MicSelectors({
  audioInputs,
  platform,
  preferredMicrophone,
  clamshellMicrophone,
  preferredLabel,
  clamshellLabel,
  systemDefaultLabel,
  bluetoothWarning,
  showBluetoothWarning,
  onChangePreferred,
  onChangeClamshell,
}: MicSelectorsProps) {
  if (audioInputs.length === 0) return null;
  const options = [
    { value: "", label: systemDefaultLabel },
    ...audioInputs.map((d) => ({
      value: d.id,
      label: d.is_bluetooth ? `${d.name} (Bluetooth)` : d.name,
    })),
  ];

  return (
    <>
      <div className="settings-grid-2">
        <div className="settings-field">
          <span>{preferredLabel}</span>
          <SelectMenu
            ariaLabel={preferredLabel}
            value={preferredMicrophone ?? ""}
            options={options}
            onChange={(val) => onChangePreferred(val || null)}
          />
        </div>

        {platform === "macos" && (
          <div className="settings-field">
            <span>{clamshellLabel}</span>
            <SelectMenu
              ariaLabel={clamshellLabel}
              value={clamshellMicrophone ?? ""}
              options={options}
              onChange={(val) => onChangeClamshell(val || null)}
            />
          </div>
        )}
      </div>
      {showBluetoothWarning && (
        <p className="settings-ai-status is-warn" role="status">
          {bluetoothWarning}
        </p>
      )}
    </>
  );
}
