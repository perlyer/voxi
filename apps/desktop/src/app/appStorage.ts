import { getDemoPreset } from "../demo";
import { resolveUiLang } from "../i18n";
import {
  isActiveEngineFound,
  type DesktopViewState,
  type SidebarView,
} from "../model";

const ONBOARDING_DONE_KEY = "voxi.onboarding_completed";
const UI_LANG_KEY = "voxi.ui_language";
const IMPORTABLE_AUDIO_EXTENSIONS = new Set([
  "mp3",
  "m4a",
  "mp4",
  "wav",
  "flac",
  "ogg",
  "aiff",
  "aif",
  "aac",
  "mov",
  "webm",
  "opus",
]);

export function isImportableAudioPath(path: string): boolean {
  const dot = path.lastIndexOf(".");
  if (dot < 0) return false;
  return IMPORTABLE_AUDIO_EXTENSIONS.has(path.slice(dot + 1).toLowerCase());
}

export function readInitialUiLanguage(): string {
  try {
    const saved = window.localStorage.getItem(UI_LANG_KEY);
    if (saved === "ru" || saved === "en") {
      return saved;
    }
  } catch {
    // Ignore storage failures in restricted contexts.
  }
  if (typeof navigator !== "undefined") {
    return navigator.language.toLowerCase().startsWith("en") ? "en" : "ru";
  }
  return "ru";
}

export function writeUiLanguage(lang: string): void {
  try {
    window.localStorage.setItem(UI_LANG_KEY, resolveUiLang(lang));
  } catch {
    // Ignore storage failures in restricted contexts.
  }
}

export function readOnboardingDone(): boolean {
  try {
    return window.localStorage.getItem(ONBOARDING_DONE_KEY) === "1";
  } catch {
    return false;
  }
}

export function writeOnboardingDone(): void {
  try {
    window.localStorage.setItem(ONBOARDING_DONE_KEY, "1");
  } catch {
    // Ignore storage failures in restricted contexts.
  }
}

export function shouldAutoOpenOnboarding(view: DesktopViewState): boolean {
  if (readOnboardingDone()) return false;
  if (view.stage !== "ready" || view.recordings.length > 0) return false;
  return (
    !isActiveEngineFound(view) ||
    !view.engine.active_model_installed ||
    view.engine.preflight_issues.length > 0
  );
}


export function initialSidebarView(): SidebarView {
  const demo = getDemoPreset();
  if (demo === "ask") return "ask";
  return "library";
}

