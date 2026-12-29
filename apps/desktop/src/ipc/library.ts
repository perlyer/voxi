import { getState } from "./recording";
import { updateDemoState } from "./demoState";
import { invoke } from "@tauri-apps/api/core";
import { getDemoPreset } from "../demo";
import type {
  AnnotationsV1,
  CalendarAttendee,
  DesktopViewState,
  ResultPathKind,
  ScreenshotEntry,
  ScreenshotStatus,
  SearchRecordingHit,
  } from "../model";

export function selectRecording(conversationId: string): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("select_recording", { conversationId });
}


export function renameRecording(
  conversationId: string,
  title: string | null,
): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    const trimmed = title?.trim() || null;
    return Promise.resolve(
      updateDemoState(demo, (base) => ({
        ...base,
        recording_title:
          base.selected_conversation_id === conversationId
            ? trimmed
            : base.recording_title,
        recordings: base.recordings.map((r) =>
          r.conversation_id === conversationId
            ? { ...r, title: trimmed ?? r.title }
            : r,
        ),
      })),
    );
  }
  return invoke<DesktopViewState>("rename_recording", {
    conversationId,
    title,
  });
}


export function deleteRecording(conversationId: string): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    return Promise.resolve(
      updateDemoState(demo, (base) => {
        const recordings = base.recordings.filter(
          (r) => r.conversation_id !== conversationId,
        );
        const deletedSelected = base.selected_conversation_id === conversationId;
        const nextSelected = deletedSelected
          ? (recordings[0]?.conversation_id ?? null)
          : base.selected_conversation_id;
        return {
          ...base,
          recordings,
          selected_conversation_id: nextSelected,
          stage: recordings.length === 0 ? "ready" : base.stage,
          turns: deletedSelected ? [] : base.turns,
          analysis: deletedSelected ? null : base.analysis,
          notes: deletedSelected ? [] : base.notes,
          screenshots: deletedSelected ? [] : base.screenshots,
          recording_title: deletedSelected
            ? (recordings[0]?.title ?? null)
            : base.recording_title,
        };
      }),
    );
  }
  return invoke<DesktopViewState>("delete_recording", { conversationId });
}


export function setRecordingProject(
  conversationId: string,
  projectId: string | null,
): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("set_recording_project", {
    conversationId,
    projectId,
  });
}


export function updateUserNotes(
  conversationId: string,
  markdown: string,
): Promise<DesktopViewState> {
  if (getDemoPreset() !== null) {
    return getState();
  }
  return invoke<DesktopViewState>("update_user_notes", {
    conversationId,
    markdown,
  });
}

export function searchRecordings(params: {
  query: string;
  projectFilter?: string | null;
  dateFromMs?: number | null;
  dateToMs?: number | null;
  onlyUnanalyzed?: boolean;
  includeOcr?: boolean;
}): Promise<SearchRecordingHit[]> {
  if (getDemoPreset() !== null) {
    return Promise.resolve([]);
  }
  return invoke<SearchRecordingHit[]>("search_recordings", {
    query: params.query,
    projectFilter: params.projectFilter ?? null,
    dateFromMs: params.dateFromMs ?? null,
    dateToMs: params.dateToMs ?? null,
    onlyUnanalyzed: params.onlyUnanalyzed ?? false,
    includeOcr: params.includeOcr ?? true,
  });
}

export function renameSpeaker(
  conversationId: string,
  oldSpeaker: string,
  newSpeaker: string,
): Promise<DesktopViewState> {
  const demo = getDemoPreset();
  if (demo !== null) {
    return Promise.resolve(updateDemoState(demo, (base) => ({ ...base, turns: base.turns.map((t) =>
        t.speaker.trim() === oldSpeaker.trim() ? { ...t, speaker: newSpeaker.trim() } : t,
      ), })));
  }
  return invoke<DesktopViewState>("rename_speaker", {
    conversationId,
    oldSpeaker,
    newSpeaker,
  });
}


export function copyTranscript(conversationId?: string): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("copy_transcript", {
    conversationId: typeof conversationId === "string" ? conversationId : null,
  });
}


export function copyAnalysis(): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("copy_analysis");
}


export function copyFullNote(noteId?: string): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("copy_full_note", {
    noteId: typeof noteId === "string" && noteId.trim() ? noteId : null,
  });
}


export function copyResultPath(kind: ResultPathKind): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("copy_result_path", { kind });
}


export function openResultFolder(conversationId?: string): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("open_result_folder", {
    conversationId: typeof conversationId === "string" ? conversationId : null,
  });
}


export function captureScreenshotNow(): Promise<ScreenshotEntry> {
  return invoke<ScreenshotEntry>("capture_screenshot_now");
}


export function toggleScreenCapturePause(): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("toggle_screen_capture_pause");
}


export function updateScreenshotAnnotations(
  conversationId: string,
  screenshotId: string,
  annotations: AnnotationsV1,
  caption: string | null,
): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("update_screenshot_annotations", {
    conversationId,
    screenshotId,
    annotations,
    caption,
  });
}


export function setScreenshotStatus(
  conversationId: string,
  screenshotId: string,
  status: ScreenshotStatus,
): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("set_screenshot_status", {
    conversationId,
    screenshotId,
    status,
  });
}


export function deleteScreenshot(
  conversationId: string,
  screenshotId: string,
): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("delete_screenshot", {
    conversationId,
    screenshotId,
  });
}


export function copyScreenshotImage(
  conversationId: string,
  screenshotId: string,
): Promise<void> {
  return invoke<void>("copy_screenshot_image", {
    conversationId,
    screenshotId,
  });
}


export interface LiveScreenshotContext {
  screenshot: ScreenshotEntry;
  audio_base_url: string | null;
  ui_language: string;
}


export function openQuickAnnotateHud(): Promise<void> {
  return invoke<void>("open_quick_annotate_hud");
}


export function getLiveScreenshotContext(
  conversationId: string,
  screenshotId: string,
): Promise<LiveScreenshotContext> {
  return invoke<LiveScreenshotContext>("get_live_screenshot_context", {
    conversationId,
    screenshotId,
  });
}


export function saveLiveScreenshotAnnotations(
  conversationId: string,
  screenshotId: string,
  annotations: AnnotationsV1,
  caption: string | null,
): Promise<void> {
  return invoke<void>("save_live_screenshot_annotations", {
    conversationId,
    screenshotId,
    annotations,
    caption,
  });
}


export function analyzeScreenshotVisual(
  conversationId: string,
  screenshotId: string,
): Promise<DesktopViewState> {
  return invoke<DesktopViewState>("analyze_screenshot_visual", {
    conversationId,
    screenshotId,
  });
}


export function listPeople(): Promise<CalendarAttendee[]> {
  if (getDemoPreset() !== null) {
    return Promise.resolve([]);
  }
  return invoke<CalendarAttendee[]>("list_people");
}


export function deletePerson(name: string): Promise<void> {
  if (getDemoPreset() !== null) {
    return Promise.resolve();
  }
  return invoke<void>("delete_person", { name });
}

