import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react";

import { searchRecordings } from "../api";
import { usePopoverDismiss } from "../hooks/useFloatingPopover";
import { getStrings } from "../i18n";
import { AsrQuickMenu, RecordingContextMenu } from "./sidebar/SidebarMenus";
import {
  ASR_MODELS,
  engineBadgeLabel,
  formatMmSs,
  formatRecordingDateTime,
  formatStorageSize,
  isActiveEngineReady,
  type AppSettings,
  type DesktopViewState,
  type RecordingSummary,
  type SearchRecordingHit,
  type SidebarView,
  type UpdateCheckResult,
} from "../model";
import { BrandMark } from "./BrandMark";
import {
  IconChevronRight,
  IconClose,
  IconCpu,
  IconOpenAi,
  IconRecordDot,
  IconSber,
  IconSearch,
  IconSettings,
  IconSparkles,
  IconUpload,
} from "./icons";
import type { SettingsCategory } from "./SettingsModal";

export interface LibrarySidebarProps {
  view: DesktopViewState;
  activeView: SidebarView;
  newRecordingPending: boolean;
  selectionLocked: boolean;
  searchInputRef?: RefObject<HTMLInputElement>;
  mobileOpen?: boolean;
  onCloseMobile?: () => void;
  onToggleAsk: () => void;
  onSelectRecording: (conversationId: string) => void;
  onOpenCitation?: (conversationId: string, timestampMs: number) => void;
  onRenameRecording: (conversationId: string, title: string | null) => void;
  onSetRecordingProject?: (conversationId: string, projectId: string | null) => void;
  onDeleteRecording: (conversationId: string) => void;
  onAnalyzeRecording?: (conversationId: string) => void;
  onBatchAnalyze?: () => void;
  onCancelBatch?: () => void;
  onCopyTranscript?: (conversationId: string) => void;
  onOpenFolder?: (conversationId: string) => void;
  onNewRecording: () => void;
  onImportAudio?: () => void;
  onOpenSettings: (category?: SettingsCategory) => void;
  onUpdateSettings: (settings: AppSettings) => Promise<boolean | void>;
  availableUpdate?: UpdateCheckResult | null;
}

function boundedTitle(value: string): string {
  return Array.from(value).slice(0, 200).join("");
}

export function LibrarySidebar({
  view,
  activeView,
  newRecordingPending,
  selectionLocked,
  searchInputRef,
  mobileOpen = false,
  onCloseMobile,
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
}: LibrarySidebarProps) {
  const [editingId, setEditingId] = useState<string | null>(null);
  const [draftTitle, setDraftTitle] = useState("");
  const [asrMenuOpen, setAsrMenuOpen] = useState(false);
  const [asrMenuCoords, setAsrMenuCoords] = useState<{
    top: number;
    left: number;
    width: number;
  } | null>(null);
  const [contextMenu, setContextMenu] = useState<{
    recording: RecordingSummary;
    x: number;
    y: number;
  } | null>(null);
  const [deleteArmed, setDeleteArmed] = useState(false);
  const [sidebarQuery, setSidebarQuery] = useState("");
  const [projectFilter, setProjectFilter] = useState<string>("");
  const [onlyUnanalyzed, setOnlyUnanalyzed] = useState(false);
  const [searchHitsState, setSearchHitsState] = useState<{
    query: string;
    hits: Map<string, SearchRecordingHit>;
  } | null>(null);

  const renameInputRef = useRef<HTMLInputElement>(null);
  const escapePressedRef = useRef(false);
  const contextMenuRef = useRef<HTMLDivElement>(null);
  const contextTriggerRef = useRef<HTMLElement | null>(null);
  const asrTriggerRef = useRef<HTMLButtonElement>(null);
  const asrMenuRef = useRef<HTMLDivElement>(null);
  const asrItemRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const installedAsrModels = ASR_MODELS.filter((m) =>
    view.engine.installed_models.includes(m.id),
  );
  const activeEngine = view.settings.asr_engine ?? "universal";

  const totalBytes = view.recordings.reduce(
    (sum, r) => sum + r.storage_bytes,
    0,
  );
  const readyForAsr = isActiveEngineReady(view);
  const normalizedSidebarQuery = sidebarQuery.trim().toLowerCase();

  const projectOptions = useMemo(() => {
    const out: Array<{ value: string; label: string }> = [];
    const seen = new Set<string>();
    for (const rule of view.settings.ai.project_rules ?? []) {
      if (!seen.has(rule.id)) {
        seen.add(rule.id);
        out.push({ value: rule.id, label: rule.name });
      }
    }
    for (const rec of view.recordings) {
      const pid = rec.project_id?.trim();
      if (pid && !seen.has(pid)) {
        seen.add(pid);
        out.push({ value: pid, label: pid });
      }
    }
    return out;
  }, [view.settings.ai.project_rules, view.recordings]);

  const unanalyzedCount = useMemo(
    () => view.recordings.filter((r) => r.has_transcript && !r.has_analysis).length,
    [view.recordings],
  );

  useEffect(() => {
    const trimmed = sidebarQuery.trim();
    if (!trimmed) {
      setSearchHitsState(null);
      return;
    }
    const normalized = trimmed.toLowerCase();
    let active = true;
    const timer = window.setTimeout(() => {
      void searchRecordings({
        query: trimmed,
        projectFilter: projectFilter || null,
        onlyUnanalyzed,
        includeOcr: true,
      })
        .then((hits) => {
          if (!active) return;
          const map = new Map<string, SearchRecordingHit>();
          for (const h of hits) map.set(h.conversation_id, h);
          setSearchHitsState({ query: normalized, hits: map });
        })
        .catch(() => {
          if (active) setSearchHitsState(null);
        });
    }, 180);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [sidebarQuery, projectFilter, onlyUnanalyzed]);

  const searchHits =
    normalizedSidebarQuery && searchHitsState?.query === normalizedSidebarQuery
      ? searchHitsState.hits
      : null;

  const visibleRecordings = useMemo(() => {
    const base = view.recordings.filter((r) => {
      if (onlyUnanalyzed && r.has_analysis) return false;
      if (projectFilter === "__none__") {
        if (r.project_id && r.project_id.trim().length > 0) return false;
      } else if (projectFilter) {
        const rule = (view.settings.ai.project_rules ?? []).find(
          (pr) => pr.id === projectFilter,
        );
        const matchesRule =
          r.project_id === projectFilter ||
          (rule &&
            rule.match_keywords.some(
              (kw) =>
                kw.trim() &&
                r.title.toLowerCase().includes(kw.trim().toLowerCase()),
            ));
        if (!matchesRule) return false;
      }
      return true;
    });
    if (!normalizedSidebarQuery) return base;
    if (searchHits !== null && searchHits.size > 0) {
      const rankOrder = Array.from(searchHits.values()).sort(
        (a, b) => b.rank - a.rank,
      );
      const byId = new Map(base.map((r) => [r.conversation_id, r]));
      const ordered: RecordingSummary[] = [];
      for (const hit of rankOrder) {
        const rec = byId.get(hit.conversation_id);
        if (rec) ordered.push(rec);
      }
      // Also keep title substring matches in case FTS didn't index an older row.
      for (const rec of base) {
        if (
          !searchHits.has(rec.conversation_id) &&
          rec.title.toLowerCase().includes(normalizedSidebarQuery)
        ) {
          ordered.push(rec);
        }
      }
      return ordered;
    }
    return base.filter((r) =>
      r.title.toLowerCase().includes(normalizedSidebarQuery),
    );
  }, [
    view.recordings,
    view.settings.ai.project_rules,
    onlyUnanalyzed,
    projectFilter,
    normalizedSidebarQuery,
    searchHits,
  ]);
  const lang = view.settings.ui_language;
  const s = getStrings(lang).sidebar;

  useEffect(() => {
    if (editingId !== null) {
      renameInputRef.current?.focus();
      renameInputRef.current?.select();
    }
  }, [editingId]);

  const closeContextMenu = useCallback(() => setContextMenu(null), []);
  const closeAsrMenu = useCallback(() => setAsrMenuOpen(false), []);
  const contextMenuRefs = useMemo(() => [contextMenuRef], []);
  const asrMenuRefs = useMemo(() => [asrTriggerRef, asrMenuRef], []);

  useEffect(() => {
    if (contextMenu === null) {
      setDeleteArmed(false);
      return;
    }
    window.addEventListener("resize", closeContextMenu);
    window.addEventListener("scroll", closeContextMenu, true);
    return () => {
      window.removeEventListener("resize", closeContextMenu);
      window.removeEventListener("scroll", closeContextMenu, true);
    };
  }, [contextMenu, closeContextMenu]);

  usePopoverDismiss({
    open: contextMenu !== null,
    refs: contextMenuRefs,
    onClose: closeContextMenu,
    eventType: "pointerdown",
    eventTarget: "document",
    focusOnEscapeRef: contextTriggerRef,
  });

  useEffect(() => {
    if (!asrMenuOpen) return;
    const updatePosition = () => {
      const el = asrTriggerRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const viewportMax = Math.max(180, window.innerWidth - 16);
      const width = Math.min(viewportMax, Math.max(rect.width, 256));
      const left = Math.max(
        8,
        Math.min(rect.left, window.innerWidth - width - 8),
      );
      setAsrMenuCoords({
        top: rect.bottom + 6,
        left,
        width,
      });
    };
    updatePosition();
    window.addEventListener("resize", updatePosition);
    return () => window.removeEventListener("resize", updatePosition);
  }, [asrMenuOpen]);

  const handleAsrKeyDown = useCallback((event: KeyboardEvent) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      const items = asrItemRefs.current.filter(
        (el): el is HTMLButtonElement => el !== null && !el.disabled,
      );
      if (items.length === 0) return;
      event.preventDefault();
      const curIdx = items.indexOf(document.activeElement as HTMLButtonElement);
      const nextIdx =
        event.key === "ArrowDown"
          ? (curIdx + 1) % items.length
          : (curIdx - 1 + items.length) % items.length;
      items[nextIdx]?.focus();
    }
  }, []);

  usePopoverDismiss({
    open: asrMenuOpen,
    refs: asrMenuRefs,
    onClose: closeAsrMenu,
    eventType: "pointerdown",
    eventTarget: "document",
    focusOnEscapeRef: asrTriggerRef,
    onKeyDown: handleAsrKeyDown,
  });

  const beginRename = (recording: RecordingSummary) => {
    if (selectionLocked) return;
    escapePressedRef.current = false;
    setContextMenu(null);
    setDraftTitle(recording.title);
    setEditingId(recording.conversation_id);
  };

  const finishRename = (recording: RecordingSummary) => {
    const next = draftTitle.trim();
    if (next !== recording.title) {
      onRenameRecording(recording.conversation_id, next === "" ? null : next);
    }
    setEditingId(null);
  };

  return (
    <aside
      className={`library-sidebar${mobileOpen ? " is-mobile-open" : ""}`}
      aria-label={s.sidebarLabel}
    >
      <header className="library-header">
        <div className="library-header__top">
          <div className="brand-lockup">
            <BrandMark
              className="brand-mark"
              mood={
                view.stage === "recording"
                  ? "recording"
                  : view.stage === "processing"
                    ? "processing"
                    : "idle"
              }
            />
            <p className="brand">Voxi</p>
          </div>
          {totalBytes > 0 && (
            <span className="library-total">{formatStorageSize(totalBytes, lang)}</span>
          )}
          {onCloseMobile && (
            <button
              type="button"
              className="mobile-sidebar-close"
              aria-label={s.closeLibrary}
              title={s.closeLibrary}
              onClick={onCloseMobile}
            >
              <IconClose />
            </button>
          )}
        </div>
        <button
          ref={asrTriggerRef}
          type="button"
          className={`engine-pill engine-pill--sidebar ${readyForAsr ? "is-ready" : "is-setup"}${
            asrMenuOpen ? " is-open" : ""
          }`}
          aria-haspopup="menu"
          aria-expanded={asrMenuOpen}
          aria-label={s.asrMenuLabel}
          onClick={() => setAsrMenuOpen((open) => !open)}
          title={s.asrMenuLabel}
        >
          <span className="engine-pill__label">
            <span className="engine-pill__icon" aria-hidden="true">
              {activeEngine === "universal" ? (
                <IconCpu />
              ) : activeEngine === "giga_am" ? (
                <IconSber />
              ) : (
                <IconOpenAi />
              )}
            </span>
            <span>{engineBadgeLabel(view)}</span>
          </span>
          <span className="engine-pill__chevron" aria-hidden="true">
            <IconChevronRight />
          </span>
        </button>

        <AsrQuickMenu
          open={asrMenuOpen}
          coords={asrMenuCoords}
          asrMenuRef={asrMenuRef}
          asrItemRefs={asrItemRefs}
          installedAsrModels={installedAsrModels}
          activeEngine={activeEngine}
          lang={lang}
          view={view}
          s={s}
          selectionLocked={selectionLocked}
          onUpdateSettings={onUpdateSettings}
          onOpenSettings={onOpenSettings}
          onClose={closeAsrMenu}
        />
      </header>

      {view.recordings.length > 0 && (
        <>
          <div className="library-search">
            <span className="library-search__icon" aria-hidden="true">
              <IconSearch />
            </span>
            <input
              ref={searchInputRef}
              type="search"
              className="library-search__input"
              aria-label={s.searchPlaceholder}
              placeholder={s.searchPlaceholder}
              value={sidebarQuery}
              onChange={(e) => setSidebarQuery(e.currentTarget.value)}
            />
            {sidebarQuery.length > 0 && (
              <button
                type="button"
                className="library-search__clear"
                aria-label={s.clearSearch}
                onClick={() => setSidebarQuery("")}
              >
                <IconClose />
              </button>
            )}
          </div>
          {(projectOptions.length > 0 || unanalyzedCount > 0) && (
            <div className="library-filters">
              {projectOptions.length > 0 && (
                <select
                  className="library-filters__select"
                  aria-label={s.projectFilterAll}
                  value={projectFilter}
                  onChange={(e) => setProjectFilter(e.currentTarget.value)}
                >
                  <option value="">{s.projectFilterAll}</option>
                  <option value="__none__">{s.projectFilterNone}</option>
                  {projectOptions.map((opt) => (
                    <option key={opt.value} value={opt.value}>
                      {opt.label}
                    </option>
                  ))}
                </select>
              )}
              <button
                type="button"
                aria-pressed={onlyUnanalyzed}
                className={`library-filters__pill${onlyUnanalyzed ? " is-active" : ""}`}
                onClick={() => setOnlyUnanalyzed((v) => !v)}
              >
                {s.onlyUnanalyzed}
              </button>
            </div>
          )}
        </>
      )}

      <nav className="library-list" aria-label={s.recordingsLabel}>
        {visibleRecordings.length === 0 &&
        (normalizedSidebarQuery.length > 0 ||
          onlyUnanalyzed ||
          projectFilter !== "") ? (
          <div className="library-empty-filter-wrap">
            <p className="library-empty-filter">
              {normalizedSidebarQuery.length > 0
                ? s.noSearchMatches
                : s.noFilterMatches}
            </p>
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={() => {
                setSidebarQuery("");
                setOnlyUnanalyzed(false);
                setProjectFilter("");
              }}
            >
              <span>{s.resetFilters}</span>
            </button>
          </div>
        ) : (
          visibleRecordings.map((recording) => {
          const selected =
            activeView === "library" &&
            recording.conversation_id === view.selected_conversation_id;
          const editing = recording.conversation_id === editingId;
          const meta = (
            <span className="library-card__meta">
              <span>{formatRecordingDateTime(recording.created_at_ms, lang)}</span>
              <span>
                {`${formatMmSs(recording.duration_ms)} · ${formatStorageSize(recording.storage_bytes, lang)}`}
              </span>
            </span>
          );

          if (editing) {
            return (
              <div
                key={recording.conversation_id}
                className="library-card library-card--editing"
                aria-current={selected ? "true" : undefined}
              >
                <input
                  ref={renameInputRef}
                  className="library-card__title-input"
                  aria-label={s.renameInputLabel(recording.title)}
                  value={draftTitle}
                  onChange={(e) => setDraftTitle(boundedTitle(e.currentTarget.value))}
                  onBlur={() => {
                    if (escapePressedRef.current) {
                      escapePressedRef.current = false;
                      setEditingId(null);
                      return;
                    }
                    finishRename(recording);
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      finishRename(recording);
                    } else if (e.key === "Escape") {
                      e.preventDefault();
                      escapePressedRef.current = true;
                      setEditingId(null);
                    }
                  }}
                />
                {meta}
              </div>
            );
          }

          const isAnalyzing =
            view.analyzing_conversation_id === recording.conversation_id;
          const isError =
            recording.status === "error" || recording.status === "failed";
          const isUntranscribed = recording.status === "recorded";

          return (
            <div
              key={recording.conversation_id}
              className="library-card-wrap"
            >
              <button
                type="button"
                className="library-card"
                aria-current={selected ? "true" : undefined}
                disabled={selectionLocked}
                onClick={() => {
                  const hit = searchHits?.get(recording.conversation_id);
                  if (hit && hit.timestamp_ms !== null && onOpenCitation) {
                    onOpenCitation(recording.conversation_id, hit.timestamp_ms);
                  } else {
                    onSelectRecording(recording.conversation_id);
                  }
                }}
                onKeyDown={(e) => {
                  if (e.key === "F2" && !selectionLocked) {
                    e.preventDefault();
                    beginRename(recording);
                  }
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  if (selectionLocked) return;
                  contextTriggerRef.current = e.currentTarget;
                  setDeleteArmed(false);
                  setContextMenu({ recording, x: e.clientX, y: e.clientY });
                }}
              >
                <span className="library-card__title-row">
                  <span
                    className="library-card__title"
                    onDoubleClick={(e) => {
                      if (selectionLocked) return;
                      e.stopPropagation();
                      beginRename(recording);
                    }}
                  >
                    {recording.title}
                  </span>
                  {isAnalyzing && (
                    <span
                      className="library-card__status-dot is-analyzing"
                      title={s.statusAnalyzing}
                      aria-label={s.statusAnalyzing}
                    />
                  )}
                  {!isAnalyzing && isError && (
                    <span
                      className="library-card__status-dot is-error"
                      title={s.statusError}
                      aria-label={s.statusError}
                    />
                  )}
                  {!isAnalyzing && !isError && isUntranscribed && (
                    <span
                      className="library-card__status-dot is-recorded"
                      title={s.statusUntranscribed}
                      aria-label={s.statusUntranscribed}
                    />
                  )}
                  {recording.has_analysis && (
                    <span
                      className="library-card__ai-badge"
                      title={s.aiAnalyzedBadge}
                      aria-label={s.aiAnalyzedBadge}
                    >
                      <IconSparkles />
                    </span>
                  )}
                </span>
                {meta}
                {(() => {
                  const hit = normalizedSidebarQuery
                    ? searchHits?.get(recording.conversation_id)
                    : undefined;
                  if (!hit || hit.source === "title") return null;
                  const srcLabel =
                    hit.source === "screen"
                      ? s.sourceScreen
                      : hit.source === "notes"
                        ? s.sourceNotes
                        : hit.source === "summary"
                          ? s.sourceSummary
                          : s.sourceSpeech;
                  return (
                    <span className="library-card__hit">
                      <span className="library-card__hit-badge">
                        <span>{srcLabel}</span>
                        {hit.timestamp_ms !== null && (
                          <span>{formatMmSs(hit.timestamp_ms)}</span>
                        )}
                      </span>
                      <span className="library-card__hit-text">{hit.snippet}</span>
                    </span>
                  );
                })()}
              </button>
              {!selectionLocked && (
                <button
                  type="button"
                  className="library-card__more-btn"
                  aria-label={s.moreActions}
                  title={s.moreActions}
                  aria-haspopup="menu"
                  onClick={(e) => {
                    e.stopPropagation();
                    const rect = e.currentTarget.getBoundingClientRect();
                    contextTriggerRef.current = e.currentTarget;
                    setDeleteArmed(false);
                    setContextMenu({ recording, x: rect.right, y: rect.bottom + 4 });
                  }}
                >
                  ⋯
                </button>
              )}
            </div>
          );
        })
        )}
      </nav>

      <RecordingContextMenu
        contextMenu={contextMenu}
        contextMenuRef={contextMenuRef}
        view={view}
        s={s}
        deleteArmed={deleteArmed}
        setDeleteArmed={setDeleteArmed}
        onBeginRename={beginRename}
        onSetProject={onSetRecordingProject}
        onAnalyzeRecording={onAnalyzeRecording}
        onCopyTranscript={onCopyTranscript}
        onOpenFolder={onOpenFolder}
        onDeleteRecording={onDeleteRecording}
        onClose={closeContextMenu}
      />

      <div className="library-footer">
        {view.batch_progress ? (
          <div className="library-batch-bar" role="status">
            <span className="library-batch-bar__text">
              {s.batchProgressLabel(
                view.batch_progress.completed,
                view.batch_progress.total,
                view.batch_progress.current_title,
              )}
            </span>
            {onCancelBatch && (
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                onClick={onCancelBatch}
              >
                {s.batchCancelBtn}
              </button>
            )}
          </div>
        ) : (
          view.settings.ai.provider !== "disabled" &&
          unanalyzedCount > 0 &&
          onBatchAnalyze && (
            <div className="library-batch-bar">
              <span className="library-batch-bar__text">
                {s.batchAnalyzeBtn(unanalyzedCount)}
              </span>
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                aria-label={s.batchAnalyzeAction}
                title={s.batchAnalyzeAction}
                disabled={selectionLocked || view.analyzing_conversation_id !== null}
                onClick={onBatchAnalyze}
              >
                <IconSparkles />
              </button>
            </div>
          )
        )}
        {availableUpdate?.update_available && availableUpdate.latest_version && (
          <button
            type="button"
            className="library-update-btn"
            onClick={() => onOpenSettings("system")}
          >
            <span>{s.updateBadge(availableUpdate.latest_version)}</span>
          </button>
        )}
        <div className="library-primary-actions">
          <button
            type="button"
            className="btn btn--primary btn--with-icon library-new-recording"
            onClick={onNewRecording}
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
          {onImportAudio && (
            <button
              type="button"
              className="btn btn--ghost btn--with-icon library-import-btn"
              title={s.importAudio}
              aria-label={s.importAudio}
              onClick={onImportAudio}
              disabled={
                selectionLocked ||
                view.recording !== null ||
                view.processing !== null
              }
            >
              <span className="btn__icon" aria-hidden="true">
                <IconUpload />
              </span>
            </button>
          )}
        </div>
        <div className="library-footer__row">
          <button
            type="button"
            className={`btn btn--ghost btn--with-icon library-ask-btn${
              activeView === "ask" ? " is-active" : ""
            }`}
            aria-pressed={activeView === "ask"}
            disabled={selectionLocked}
            onClick={onToggleAsk}
          >
            <span className="btn__icon" aria-hidden="true">
              <IconSparkles />
            </span>
            <span>{s.askVoxi}</span>
          </button>
          <button
            type="button"
            className={`btn btn--ghost btn--subtle btn--with-icon library-settings-icon-btn${
              availableUpdate?.update_available ? " has-update" : ""
            }`}
            aria-label={s.settings}
            title={s.settings}
            onClick={() => onOpenSettings("speech")}
          >
            <span className="btn__icon" aria-hidden="true">
              <IconSettings />
            </span>
          </button>
        </div>
      </div>
    </aside>
  );
}
