import { useEffect, useState, type ReactNode } from "react";

import { getStrings } from "../i18n";
import { CursorDotField } from "./AsciiEffects";
import { IconList, IconRecordDot } from "./icons";
import { LibrarySidebar, type LibrarySidebarProps } from "./LibrarySidebar";

export interface AppShellProps extends LibrarySidebarProps {
  hideSidebar?: boolean;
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
  onToggleAsk,
  onSelectRecording,
  onOpenCitation,
  onRenameRecording,
  onSetRecordingProject,
  onDeleteRecording,
  onAnalyzeRecording,
  onBatchAnalyze,
  onCancelBatch,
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
  const [mobileSidebarOpen, setMobileSidebarOpen] = useState(false);
  const s = getStrings(view.settings.ui_language).sidebar;
  const hasRecordings =
    !hideSidebar &&
    (view.recordings.length > 0 ||
      view.recording !== null ||
      view.processing !== null);

  useEffect(() => {
    if (!mobileSidebarOpen) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setMobileSidebarOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mobileSidebarOpen]);

  return (
    <main
      className={`app-shell ${
        hasRecordings ? "app-shell--library" : "app-shell--empty"
      }`}
    >
      {toast}
      {hasRecordings && (
        <>
          <div className="mobile-sidebar-bar">
            <div className="mobile-sidebar-bar__left">
              <button
                type="button"
                className="mobile-sidebar-bar__toggle"
                aria-label={s.openLibrary}
                aria-expanded={mobileSidebarOpen}
                onClick={() => setMobileSidebarOpen((v) => !v)}
              >
                <IconList />
              </button>
              <span className="mobile-sidebar-bar__brand">Voxi</span>
            </div>
            <button
              type="button"
              className="btn btn--primary btn--compact btn--with-icon"
              onClick={() => {
                setMobileSidebarOpen(false);
                onNewRecording();
              }}
              disabled={
                selectionLocked ||
                newRecordingPending ||
                view.recording !== null ||
                view.processing !== null
              }
            >
              <span className="btn__icon btn__icon--rec" aria-hidden="true">
                <IconRecordDot />
              </span>
              <span>{s.newRecording}</span>
            </button>
          </div>
          {mobileSidebarOpen && (
            <div
              className="mobile-sidebar-backdrop"
              aria-hidden="true"
              onClick={() => setMobileSidebarOpen(false)}
            />
          )}
          <LibrarySidebar
            view={view}
            activeView={activeView}
            newRecordingPending={newRecordingPending}
            selectionLocked={selectionLocked}
            searchInputRef={searchInputRef}
            mobileOpen={mobileSidebarOpen}
            onCloseMobile={() => setMobileSidebarOpen(false)}
            onToggleAsk={() => {
              setMobileSidebarOpen(false);
              onToggleAsk();
            }}
            onSelectRecording={(id) => {
              setMobileSidebarOpen(false);
              onSelectRecording(id);
            }}
            onOpenCitation={
              onOpenCitation
                ? (id, ts) => {
                    setMobileSidebarOpen(false);
                    onOpenCitation(id, ts);
                  }
                : undefined
            }
            onRenameRecording={onRenameRecording}
            onSetRecordingProject={onSetRecordingProject}
            onDeleteRecording={onDeleteRecording}
            onAnalyzeRecording={onAnalyzeRecording}
            onBatchAnalyze={onBatchAnalyze}
            onCancelBatch={onCancelBatch}
            onCopyTranscript={onCopyTranscript}
            onOpenFolder={onOpenFolder}
            onNewRecording={() => {
              setMobileSidebarOpen(false);
              onNewRecording();
            }}
            onImportAudio={onImportAudio}
            onOpenSettings={(cat) => {
              setMobileSidebarOpen(false);
              onOpenSettings(cat);
            }}
            onUpdateSettings={onUpdateSettings}
            availableUpdate={availableUpdate}
          />
        </>
      )}
      <div className="app-main">
        <CursorDotField dimmed={view.stage === "result_ready"} />
        {children}
      </div>
    </main>
  );
}
