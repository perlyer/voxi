import { currentDemoState } from "./demoState";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { buildDemoState, getDemoPreset } from "../demo";
import type {
  CalendarMeeting,
  DesktopViewState,
  DictationHistoryItem,
  DictationStatusView,
  LiveBookmarkResult,
  MeetingBriefResponse,
  } from "../model";

const STATE_EVENT = "voxi://state";

export function getState(): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    return Promise.resolve(currentDemoState(demo));
  }
  return invoke<DesktopViewState>("get_state");
}


export function startRecording(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("start_recording");
}


export function stopRecording(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("stop_recording");
}


export function reTranscribe(conversationId: string): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("re_transcribe", { conversationId });
}


export function importAudioFiles(paths: string[]): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("import_audio_files", { paths });
}


export function pickAndImportAudioFiles(): Promise<DesktopViewState | null> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(null);
  }
  return invoke<DesktopViewState | null>("pick_and_import_audio_files");
}


export function pickCustomGgufModel(): Promise<string | null> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(null);
  }
  return invoke<string | null>("pick_custom_gguf_model");
}


export function unloadAsrModel(): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("unload_asr_model");
}


export function saveLiveMemo(markdown: string): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("save_live_memo", { markdown });
}


export function addLiveBookmark(label?: string | null): Promise<LiveBookmarkResult> {
  if (getDemoPreset() !== null) {
    return Promise.resolve({
      timestamp_ms: 0,
      memo: `- [00:00] ${label?.trim() || "Bookmark"}\n`,
    });
  }
  return invoke<LiveBookmarkResult>("add_live_bookmark", {
    label: label?.trim() ? label.trim() : null,
  });
}


export function getUpcomingMeetings(requestAccess = false): Promise<CalendarMeeting[]> {
  if (getDemoPreset() !== null) {
    return Promise.resolve([]);
  }
  return invoke<CalendarMeeting[]>("get_upcoming_meetings", { requestAccess });
}


export function generateMeetingBrief(meeting: CalendarMeeting): Promise<MeetingBriefResponse> {
  if (getDemoPreset() !== null) {
    return Promise.resolve({ brief_markdown: "", related_ids: [] });
  }
  return invoke<MeetingBriefResponse>("generate_meeting_brief", { meeting });
}


export function startRecordingForMeeting(meeting: CalendarMeeting): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("start_recording_for_meeting", { meeting });
}


export function toggleDictation(): Promise<DictationStatusView> {
  if (getDemoPreset() !== null) {
    return Promise.resolve({ phase: "idle", elapsed_ms: 0, pasted: false });
  }
  return invoke<DictationStatusView>("toggle_dictation");
}


export function cancelDictation(): Promise<DictationStatusView> {
  if (getDemoPreset() !== null) {
    return Promise.resolve({ phase: "idle", elapsed_ms: 0, pasted: false });
  }
  return invoke<DictationStatusView>("cancel_dictation");
}


export function getDictationStatus(): Promise<DictationStatusView> {
  if (getDemoPreset() !== null) {
    return Promise.resolve({ phase: "idle", elapsed_ms: 0, pasted: false });
  }
  return invoke<DictationStatusView>("get_dictation_status");
}


export function getDictationHistory(): Promise<DictationHistoryItem[]> {
  if (getDemoPreset() !== null) {
    return Promise.resolve([]);
  }
  return invoke<DictationHistoryItem[]>("get_dictation_history");
}


export function subscribeDictationState(
  handler: (status: DictationStatusView) => void,
): Promise<UnlistenFn> {
  if (getDemoPreset() !== null) {
    return Promise.resolve(() => {});
  }
  return listen<DictationStatusView>("voxi://dictation-state", (event) => {
    handler(event.payload);
  });
}


export function subscribeState(
  onState: (raw: DesktopViewState) => void,
): Promise<UnlistenFn> {
  const demo = getDemoPreset();
  if (demo === "recording") {
    let tick = 1;
    const id = window.setInterval(() => {
      onState(buildDemoState("recording", tick++));
    }, 100);
    return Promise.resolve(() => window.clearInterval(id));
  }
  if (demo !== null) {
    return Promise.resolve(() => {});
  }
  return listen<DesktopViewState>(STATE_EVENT, (event) => {
    onState(event.payload);
  });
}
