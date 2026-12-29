import type { MutableRefObject } from "react";

import type {
  AppSettings,
  DesktopViewState,
  ModelId,
  UpdateCheckResult,
  WindowsEngineKind,
} from "../../model";

export type SettingsCategory =
  | "recording"
  | "speech"
  | "diarization"
  | "dictation"
  | "screen"
  | "ai"
  | "templates"
  | "integrations"
  | "shortcuts"
  | "general"
  | "system"
  | "assistant";

const VALID_SETTINGS_CATEGORIES: ReadonlySet<string> = new Set<SettingsCategory>([
  "recording",
  "speech",
  "diarization",
  "dictation",
  "screen",
  "ai",
  "templates",
  "integrations",
  "shortcuts",
  "general",
  "system",
]);

export function normalizeSettingsCategory(value: unknown): SettingsCategory {
  if (value === "assistant") return "ai";
  return typeof value === "string" && VALID_SETTINGS_CATEGORIES.has(value)
    ? (value as SettingsCategory)
    : "speech";
}

const MAC_KEY_SYMBOLS = new Set(["⌘", "⇧", "⌥", "⌃", "←", "→"]);

export function eventToTauriShortcut(e: KeyboardEvent): string | null {
  const key = e.key;
  if (
    key === "Meta" ||
    key === "Control" ||
    key === "Shift" ||
    key === "Alt" ||
    key === "CapsLock" ||
    key === "Tab"
  ) {
    return null;
  }
  const hasPrimary = e.metaKey || e.ctrlKey;
  if (!hasPrimary && !e.altKey) {
    return null;
  }
  const mods: string[] = [];
  if (hasPrimary) mods.push("CmdOrCtrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");

  let normalizedKey = "";
  if (e.code.startsWith("Digit")) {
    normalizedKey = e.code.slice(5);
  } else if (e.code.startsWith("Key")) {
    normalizedKey = e.code.slice(3).toUpperCase();
  } else if (/^F([1-9]|1[0-2])$/.test(key)) {
    normalizedKey = key;
  } else if (key === " ") {
    normalizedKey = "Space";
  } else if (key.length === 1 && /[a-zA-Z0-9]/.test(key)) {
    normalizedKey = key.toUpperCase();
  } else {
    return null;
  }
  return [...mods, normalizedKey].join("+");
}

export function KeyCombo({ keys }: { keys: readonly string[] }) {
  return (
    <span className="key-combo">
      {keys.map((k, idx) => {
        const isSym = MAC_KEY_SYMBOLS.has(k);
        const isWide = k.length > 2;
        return (
          <kbd
            key={`${k}-${idx}`}
            className={`keycap${isSym ? " keycap--sym" : ""}${isWide ? " keycap--wide" : ""}`}
          >
            {k}
          </kbd>
        );
      })}
    </span>
  );
}

export const CUSTOM_AI_MODEL_VALUE = "__voxi_custom_model__";
export const VOXI_GITHUB_URL = "https://github.com/perlyer/Voxi";

export function parseExcludedTokens(raw: string): string[] {
  return raw
    .split(/[\n,;]+/)
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
}

export function mergeExcludedApps(
  current: readonly string[],
  additions: readonly string[],
): string[] {
  const next = [...current];
  const seen = new Set(next.map((a) => a.toLowerCase()));
  for (const item of additions) {
    const lower = item.toLowerCase();
    if (!seen.has(lower)) {
      seen.add(lower);
      next.push(item);
    }
  }
  return next;
}

export function clampInt(
  raw: string,
  min: number,
  max: number,
  fallback: number,
): number {
  const parsed = Math.round(Number(raw.trim()));
  if (!Number.isFinite(parsed)) return fallback;
  return Math.min(max, Math.max(min, parsed));
}

export function parseKeywords(raw: string): string[] {
  return raw
    .split(",")
    .map((k) => k.trim())
    .filter((k) => k.length > 0);
}

export interface SettingsModalProps {
  view: DesktopViewState;
  pendingDownload: boolean;
  initialCategory?: SettingsCategory;
  initialUpdateInfo?: UpdateCheckResult | null;
  onUpdateChecked?: (info: UpdateCheckResult) => void;
  onClose: () => void;
  requestCloseRef?: MutableRefObject<(() => void) | null>;
  onSaveSettings: (settings: AppSettings) => Promise<boolean | void>;
  onDownloadModel: (modelId: ModelId) => void;
  onDownloadEngine: (kind: WindowsEngineKind) => void;
  onDownloadSherpaEngine: () => void;
  onDownloadDiarizationModel?: (modelId: string) => void;
  onDeleteStorageItems?: (itemIds: string[]) => Promise<boolean | void>;
  onCancelDownload: () => void;
  onCheckPreflight: () => void;
  onCopyDiagnostics: () => void;
  onOpenOnboarding?: () => void;
  onStartLlamaServer?: (modelPath: string) => Promise<boolean | void>;
  onStopLlamaServer?: () => void;
  onDownloadLlamaModel?: (modelId: string) => void;
}
