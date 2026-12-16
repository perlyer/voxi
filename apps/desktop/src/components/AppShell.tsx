import type { ReactNode, RefObject } from "react";

import type {
  AppSettings,
  DesktopViewState,
  SidebarView,
  UpdateCheckResult,
} from "../model";
import { CursorDotField } from "./AsciiEffects";
import { LibrarySidebar } from "./LibrarySidebar";
import type { SettingsCategory } from "./SettingsModal";

export interface AppShellProps {
  view: DesktopViewState;
  activeView: SidebarView;
  newRecordingPending: boolean;
  selectionLocked: boolean;
  hideSidebar?: boolean;
  searchInputRef?: RefObject<HTMLInputElement>;
  onChangeView: (view: SidebarView) => void;
  onToggleAsk: () => void;
  onSelectRecording: (conversationId: string) => void;
  onRenameRecording: (conversationId: string, title: string | null) => void;
  onDeleteRecording: (conversationId: string) => void;
  onAnalyzeRecording?: (conversationId: string) => void;
  onCopyTranscript?: (conversationId: string) => void;
  onOpenFolder?: (conversationId: string) => void;
  onNewRecording: () => void;
  onImportAudio?: () => void;
  onOpenSettings: (category?: SettingsCategory) => void;
  onUpdateSettings: (settings: AppSettings) => Promise<boolean | void>;
  availableUpdate?: UpdateCheckResult | null;
  children: ReactNode;
  toast?: ReactNode;
}

export function AppShell({
  view,
  activeView,
  newRecordingPending,
  selectionLocked,
  hideSidebar = false,
  searchInputRef,
  onChangeView,
  onToggleAsk,
  onSelectRecording,
  onRenameRecording,
  onDeleteRecording,
  onAnalyzeRecording,
  onCopyTranscript,
  onOpenFolder,
  onNewRecording,
  onImportAudio,
  onOpenSettings,
  onUpdateSettings,
  availableUpdate = null,
  children,
  toast = null,
}: AppShellProps) {
  const hasRecordings =
    !hideSidebar &&
    (view.recordings.length > 0 ||
      view.recording !== null ||
      view.processing !== null);

  return (
    <main
      className={`app-shell ${
        hasRecordings ? "app-shell--library" : "app-shell--empty"
      }`}
    >
      {toast}
      {hasRecordings && (
        <LibrarySidebar
          view={view}
          activeView={activeView}
          newRecordingPending={newRecordingPending}
          selectionLocked={selectionLocked}
          searchInputRef={searchInputRef}
          onChangeView={onChangeView}
          onToggleAsk={onToggleAsk}
          onSelectRecording={onSelectRecording}
          onRenameRecording={onRenameRecording}
          onDeleteRecording={onDeleteRecording}
          onAnalyzeRecording={onAnalyzeRecording}
          onCopyTranscript={onCopyTranscript}
          onOpenFolder={onOpenFolder}
          onNewRecording={onNewRecording}
          onImportAudio={onImportAudio}
          onOpenSettings={onOpenSettings}
          onUpdateSettings={onUpdateSettings}
          availableUpdate={availableUpdate}
        />
      )}
      <div className={`app-main${activeView === "graph" ? " app-main--graph" : ""}`}>
        {activeView !== "graph" && (
          <CursorDotField dimmed={view.stage === "result_ready"} />
        )}
        {children}
      </div>
    </main>
  );
}
