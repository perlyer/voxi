export { useFocusTrap, useFocusTrap as useDialogFocusTrap } from "../hooks/useFocusTrap";

import { useEffect, useState } from "react";

import { listAudioInputs } from "../api";
import {
  modelsForEngine,
  type AsrEngine,
  type AudioInputDevice,
  type DownloadProgress,
  type ModelId,
  type ModelInfo,
} from "../model";
import { SelectMenu } from "./SelectMenu";

export function sherpaEstimatedSizeMb(platform: string): number {
  if (platform === "windows") return 30;
  if (platform === "linux") return 27;
  return 20;
}

export function computeDownloadPercent(
  download: DownloadProgress | null | undefined,
): number {
  if (!download || download.total_bytes <= 0) return 0;
  return Math.min(
    100,
    Math.round((download.received_bytes / download.total_bytes) * 100),
  );
}

export type AsrModelFilter = "recommended" | "ru" | "all";

export function filterVisibleAsrModels(
  engine: AsrEngine,
  filter: AsrModelFilter,
  selectedModelId: ModelId,
  installedModels: readonly ModelId[],
): ModelInfo[] {
  const all = modelsForEngine(engine);
  if (engine !== "universal") return all;
  return all.filter((m) => {
    if (filter === "all") return true;
    if (filter === "ru") return Boolean(m.supportsRu);
    return (
      Boolean(m.recommended) ||
      m.id === selectedModelId ||
      installedModels.includes(m.id)
    );
  });
}

export function resolveActiveMicInfo(
  audioInputs: readonly AudioInputDevice[],
  preferredMicrophone: string | null | undefined,
): {
  selectedDevice: AudioInputDevice | undefined;
  defaultDevice: AudioInputDevice | undefined;
  isBluetooth: boolean;
} {
  const selectedDevice = audioInputs.find(
    (d) =>
      preferredMicrophone &&
      (d.id === preferredMicrophone || d.name === preferredMicrophone),
  );
  const defaultDevice = audioInputs.find((d) => d.is_default);
  return {
    selectedDevice,
    defaultDevice,
    isBluetooth: Boolean((selectedDevice ?? defaultDevice)?.is_bluetooth),
  };
}

export function useAudioInputs(): AudioInputDevice[] {
  const [audioInputs, setAudioInputs] = useState<AudioInputDevice[]>([]);
  useEffect(() => {
    let active = true;
    void listAudioInputs()
      .then((list) => {
        if (active && Array.isArray(list)) {
          setAudioInputs(list);
        }
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);
  return audioInputs;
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
