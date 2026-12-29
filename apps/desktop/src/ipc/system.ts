import { getState } from "./recording";
import { updateDemoState } from "./demoState";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getDemoPreset } from "../demo";
import {
  APP_VERSION,
  AppSettings,
  AudioInputDevice,
  CallDetectedPayload,
  DesktopViewState,
  DiarizationEndpointTestResult,
  ModelId,
  StorageItem,
  UpdateCheckResult,
  WebhookConfig,
  WebhookTestResult,
  WindowsEngineKind,
} from "../model";

export function getDefaultMicrophone(): Promise<string | null> {
  if (getDemoPreset() !== null) {
    return Promise.resolve("MacBook Pro Microphone");
  }
  return invoke<string | null>("get_default_microphone");
}


export function listAudioInputs(): Promise<AudioInputDevice[]> {
  if (getDemoPreset() !== null) {
    return Promise.resolve([
      { id: "builtin-mic", name: "MacBook Pro Microphone", is_default: true, is_bluetooth: false },
      { id: "airpods-mic", name: "AirPods Pro", is_default: false, is_bluetooth: true },
    ]);
  }
  return invoke<AudioInputDevice[]>("list_audio_inputs");
}


export function updateSettings(settings: AppSettings): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    return Promise.resolve(updateDemoState(demo, (base) => ({ ...base, engine: {
        ...base.engine,
        active_model_installed: base.engine.installed_models.includes(
          settings.model_id,
        ),
      },
      settings, })));
  }
  return invoke<DesktopViewState>("update_settings", { settings });
}


export function downloadModel(modelId: ModelId): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("download_model", { modelId });
}


export function downloadEngine(kind: WindowsEngineKind): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("download_engine", { kind });
}


export function downloadSherpaEngine(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("download_sherpa_engine");
}


export function downloadDiarizationModel(
  modelId: string,
): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("download_diarization_model", { modelId });
}


export function pickDiarizationFile(
  kind: "onnx" | "dir",
): Promise<string | null> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(null);
  }
  return invoke<string | null>("pick_diarization_file", { kind });
}


export function testDiarizationEndpoint(
  url: string,
  apiKey?: string | null,
): Promise<DiarizationEndpointTestResult> {
  if (getDemoPreset() !== null) {
    return Promise.resolve({ ok: true, message: "HTTP 200" });
  }
  return invoke<DiarizationEndpointTestResult>("test_diarization_endpoint", {
    url,
    apiKey: apiKey ?? null,
  });
}


export function getStorageUsage(): Promise<StorageItem[]> {
  if (getDemoPreset() !== null) {
    return Promise.resolve([
      {
        id: "model:large_v3_turbo",
        kind: "model",
        label: "Large v3 Turbo",
        bytes: 574 * 1024 * 1024,
        active: true,
      },
      {
        id: "model:base",
        kind: "model",
        label: "Base",
        bytes: 148 * 1024 * 1024,
        active: false,
      },
      {
        id: "model:podlodka_turbo_ru",
        kind: "model",
        label: "Podlodka Turbo RU",
        bytes: 834 * 1024 * 1024,
        active: false,
      },
      {
        id: "engine:sherpa",
        kind: "engine",
        label: "sherpa-onnx (GigaAM)",
        bytes: 21 * 1024 * 1024,
        active: false,
      },
      {
        id: "cache:spool",
        kind: "cache",
        label: "Temp cache & spool",
        bytes: 12 * 1024 * 1024,
        active: false,
      },
    ]);
  }
  return invoke<StorageItem[]>("get_storage_usage");
}


export function deleteStorageItems(itemIds: string[]): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("delete_storage_items", { itemIds });
}


export function cancelDownload(): Promise<void> {
  return invoke<void>("cancel_download");
}


export function checkPreflight(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("check_preflight");
}


export function copyDiagnostics(): Promise<void> {
  return invoke<void>("copy_diagnostics");
}


export function openPermissionSettings(
  kind: "microphone" | "screen_recording" | "calendar",
): Promise<void> {
  return invoke<void>("open_permission_settings", { kind });
}


export function checkUpdates(): Promise<UpdateCheckResult> {
  if (getDemoPreset() !== null) {
    return Promise.resolve({
      current_version: APP_VERSION,
      latest_version: APP_VERSION,
      update_available: false,
      release_url: "https://github.com/perlyer/Voxi/releases",
      notes: null,
      error: null,
      download_url: null,
      asset_name: null,
      asset_size: null,
      sha256_url: null,
      can_auto_install: false,
    });
  }
  return invoke<UpdateCheckResult>("check_updates");
}


export function installUpdate(
  downloadUrl: string,
  assetName: string,
  sha256Url?: string | null,
): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("install_update", {
    downloadUrl,
    assetName,
    sha256Url: sha256Url ?? null,
  });
}


export function openExternalUrl(url: string): Promise<void> {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return Promise.reject(new Error("Invalid external URL"));
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
    return Promise.reject(new Error("Blocked unsafe external URL protocol"));
  }
  if (getDemoPreset() !== null) {
    window.open(parsed.toString(), "_blank", "noopener,noreferrer");
    return Promise.resolve();
  }
  return invoke<void>("open_external_url", { url: parsed.toString() });
}


export function dismissDetectedCall(sessionKey: string): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("dismiss_detected_call", { sessionKey });
}


export function ignoreCallDetectionApp(appName: string): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("ignore_call_detection_app", { appName });
}


export function subscribeCallDetected(
  handler: (payload: CallDetectedPayload) => void,
): Promise<UnlistenFn> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(() => {});
  }
  return listen<CallDetectedPayload>("voxi://call-detected", (event) => {
    handler(event.payload);
  });
}


export function subscribeSilencePrompt(
  handler: (silentSecs: number) => void,
): Promise<UnlistenFn> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(() => {});
  }
  return listen<number | { silent_secs?: number }>("voxi://call-silence-prompt", (event) => {
    const raw = event.payload;
    const secs = typeof raw === "number" ? raw : Number(raw?.silent_secs ?? 0);
    if (secs > 0) handler(secs);
  });
}


export function testWebhook(hook: WebhookConfig): Promise<WebhookTestResult> {
  if (getDemoPreset() !== null) {
    return Promise.resolve({ ok: true, status: 200, message: "HTTP 200" });
  }
  return invoke<WebhookTestResult>("test_webhook", { hook });
}

