import {
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";

import { getStrings } from "../i18n";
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
  type SidebarView,
  type UpdateCheckResult,
} from "../model";
import { BrandMark } from "./BrandMark";
import {
  IconCheck,
  IconChevronRight,
  IconClose,
  IconCpu,
  IconGraph,
  IconList,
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

  const renameInputRef = useRef<HTMLInputElement>(null);
  const escapePressedRef = useRef(false);
  const contextMenuRef = useRef<HTMLDivElement>(null);
  const asrTriggerRef = useRef<HTMLButtonElement>(null);
  const asrMenuRef = useRef<HTMLDivElement>(null);
  const asrItemRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const installedAsrModels = ASR_MODELS.filter((m) =>
    view.engine.installed_models.includes(m.id),
  );
  asrItemRefs.current.length = installedAsrModels.length + 1;
  const activeEngine = view.settings.asr_engine ?? "universal";
  const showGraph = view.settings.show_graph !== false;

  const totalBytes = view.recordings.reduce(
    (sum, r) => sum + r.storage_bytes,
    0,
  );
  const readyForAsr = isActiveEngineReady(view);
  const normalizedSidebarQuery = sidebarQuery.trim().toLowerCase();
  const visibleRecordings = normalizedSidebarQuery
    ? view.recordings.filter((r) =>
        r.title.toLowerCase().includes(normalizedSidebarQuery),
      )
    : view.recordings;
  const lang = view.settings.ui_language;
  const s = getStrings(lang).sidebar;

  useEffect(() => {
    if (editingId !== null) {
      renameInputRef.current?.focus();
      renameInputRef.current?.select();
    }
  }, [editingId]);

  useEffect(() => {
    if (contextMenu === null) {
      setDeleteArmed(false);
      return;
    }
    const close = (event: PointerEvent) => {
      if (
        event.target instanceof Node &&
        contextMenuRef.current?.contains(event.target)
      ) {
        return;
      }
      setContextMenu(null);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setContextMenu(null);
      }
    };
    const dismiss = () => setContextMenu(null);
    document.addEventListener("pointerdown", close);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", dismiss);
    window.addEventListener("scroll", dismiss, true);
    return () => {
      document.removeEventListener("pointerdown", close);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", dismiss);
      window.removeEventListener("scroll", dismiss, true);
    };
  }, [contextMenu]);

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

    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (
        asrTriggerRef.current?.contains(target) ||
        asrMenuRef.current?.contains(target)
      ) {
        return;
      }
      setAsrMenuOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setAsrMenuOpen(false);
        asrTriggerRef.current?.focus();
        return;
      }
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
    };

    document.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("resize", updatePosition);
    return () => {
      document.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("resize", updatePosition);
    };
  }, [asrMenuOpen]);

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
    <aside className="library-sidebar" aria-label={s.sidebarLabel}>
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

        {asrMenuOpen &&
          asrMenuCoords &&
          createPortal(
            <div
              ref={asrMenuRef}
              className="quick-menu"
              role="menu"
              aria-label={s.asrMenuLabel}
              style={
                {
                  "--quick-menu-top": `${asrMenuCoords.top}px`,
                  "--quick-menu-left": `${asrMenuCoords.left}px`,
                  "--quick-menu-width": `${asrMenuCoords.width}px`,
                } as CSSProperties
              }
            >
              <div className="quick-menu__header">
                <span>{s.asrMenuLabel}</span>
              </div>
              {installedAsrModels.length === 0 ? (
                <div className="quick-menu__empty">{s.asrMenuEmpty}</div>
              ) : (
                <div className="quick-menu__list">
                  {installedAsrModels.map((model, idx) => {
                    const active =
                      activeEngine === model.engine &&
                      view.settings.model_id === model.id;
                    return (
                      <button
                        key={model.id}
                        ref={(el) => {
                          asrItemRefs.current[idx] = el;
                        }}
                        type="button"
                        role="menuitemradio"
                        aria-checked={active}
                        disabled={selectionLocked}
                        className={`quick-menu__item${active ? " is-selected" : ""}`}
                        title={model.name}
                        onClick={() => {
                          setAsrMenuOpen(false);
                          void onUpdateSettings({
                            ...view.settings,
                            asr_engine: model.engine,
                            model_id: model.id,
                            custom_gguf_model_path: null,
                            engine_models: {
                              ...(view.settings.engine_models ?? {}),
                              [model.engine]: model.id,
                            },
                          });
                        }}
                      >
                        <span className="quick-menu__item-icon" aria-hidden="true">
                          {model.engine === "universal" ? (
                            <IconCpu />
                          ) : model.engine === "giga_am" ? (
                            <IconSber />
                          ) : (
                            <IconOpenAi />
                          )}
                        </span>
                        <span className="quick-menu__item-label">
                          {model.name}
                        </span>
                        <span className="quick-menu__item-meta">
                          {model.badge ??
                            `${model.sizeMb} ${getStrings(lang).settings.modelMb}`}
                        </span>
                        {active && (
                          <span className="quick-menu__check" aria-hidden="true">
                            <IconCheck />
                          </span>
                        )}
                      </button>
                    );
                  })}
                </div>
              )}
              <div className="quick-menu__divider" />
              <button
                ref={(el) => {
                  asrItemRefs.current[installedAsrModels.length] = el;
                }}
                type="button"
                role="menuitem"
                className="quick-menu__action"
                onClick={() => {
                  setAsrMenuOpen(false);
                  onOpenSettings("speech");
                }}
              >
                <IconSettings />
                <span>{s.asrOpenSettings}</span>
              </button>
            </div>,
            document.body,
          )}
        {showGraph && (
          <div className="library-mode-switch" role="tablist" aria-label={s.sidebarLabel}>
            <button
              type="button"
              role="tab"
              aria-selected={activeView === "library"}
              className={`library-mode-btn${activeView === "library" ? " is-active" : ""}`}
              disabled={selectionLocked}
              onClick={() => onChangeView("library")}
            >
              <IconList />
              <span>{s.viewRecordings}</span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={activeView === "graph"}
              className={`library-mode-btn${activeView === "graph" ? " is-active" : ""}`}
              disabled={selectionLocked}
              onClick={() => onChangeView("graph")}
            >
              <IconGraph />
              <span>{s.viewGraph}</span>
            </button>
          </div>
        )}
      </header>

      {view.recordings.length > 0 && (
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
      )}

      <nav className="library-list" aria-label={s.recordingsLabel}>
        {visibleRecordings.length === 0 && normalizedSidebarQuery.length > 0 ? (
          <p className="library-empty-filter">{s.noSearchMatches}</p>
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
                onClick={() => onSelectRecording(recording.conversation_id)}
                onKeyDown={(e) => {
                  if (e.key === "F2" && !selectionLocked) {
                    e.preventDefault();
                    beginRename(recording);
                  }
                }}
                onContextMenu={(e) => {
                  e.preventDefault();
                  if (selectionLocked) return;
                  setDeleteArmed(false);
                  const x = Math.max(8, Math.min(e.clientX, window.innerWidth - 196));
                  const y = Math.max(8, Math.min(e.clientY, window.innerHeight - 230));
                  setContextMenu({ recording, x, y });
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
                    setDeleteArmed(false);
                    const x = Math.max(8, Math.min(rect.right - 180, window.innerWidth - 196));
                    const y = Math.max(8, Math.min(rect.bottom + 4, window.innerHeight - 230));
                    setContextMenu({ recording, x, y });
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

      {contextMenu !== null &&
        createPortal(
          <div
            ref={contextMenuRef}
            className="library-context-menu"
            role="menu"
            style={
              {
                "--context-menu-x": `${contextMenu.x}px`,
                "--context-menu-y": `${contextMenu.y}px`,
              } as CSSProperties
            }
          >
            {deleteArmed ? (
              <>
                <p className="library-context-menu__prompt">{s.deletePrompt}</p>
                <button
                  type="button"
                  role="menuitem"
                  className="library-context-menu__danger"
                  onClick={() => {
                    const id = contextMenu.recording.conversation_id;
                    setContextMenu(null);
                    onDeleteRecording(id);
                  }}
                >
                  {s.deleteBtn}
                </button>
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => setDeleteArmed(false)}
                >
                  {s.cancelBtn}
                </button>
              </>
            ) : (
              <>
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => beginRename(contextMenu.recording)}
                >
                  {s.renameBtn}
                </button>
                {onAnalyzeRecording && (
                  <button
                    type="button"
                    role="menuitem"
                    disabled={
                      view.analyzing_conversation_id !== null ||
                      view.settings.ai.provider === "disabled"
                    }
                    onClick={() => {
                      const id = contextMenu.recording.conversation_id;
                      setContextMenu(null);
                      onAnalyzeRecording(id);
                    }}
                  >
                    {s.analyzeAction}
                  </button>
                )}
                {onCopyTranscript && (
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => {
                      const id = contextMenu.recording.conversation_id;
                      setContextMenu(null);
                      onCopyTranscript(id);
                    }}
                  >
                    {s.copyTranscriptAction}
                  </button>
                )}
                {onOpenFolder && (
                  <button
                    type="button"
                    role="menuitem"
                    onClick={() => {
                      const id = contextMenu.recording.conversation_id;
                      setContextMenu(null);
                      onOpenFolder(id);
                    }}
                  >
                    {s.revealFolderAction}
                  </button>
                )}
                <button
                  type="button"
                  role="menuitem"
                  className="library-context-menu__danger"
                  disabled={
                    view.processing?.conversation_id ===
                      contextMenu.recording.conversation_id ||
                    view.analyzing_conversation_id ===
                      contextMenu.recording.conversation_id
                  }
                  onClick={() => setDeleteArmed(true)}
                >
                  {s.deleteBtn}
                </button>
              </>
            )}
          </div>,
          document.body,
        )}

      <div className="library-footer">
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
