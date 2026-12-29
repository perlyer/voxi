import {
  useEffect,
  useLayoutEffect,
  useState,
  type CSSProperties,
  type KeyboardEvent as ReactKeyboardEvent,
  type MutableRefObject,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";

import type { AnchoredPopoverCoords } from "../../hooks/useFloatingPopover";
import { getStrings, type UiStrings } from "../../i18n";
import type {
  AppSettings,
  AsrEngine,
  DesktopViewState,
  ModelInfo,
  RecordingSummary,
} from "../../model";
import { IconCheck, IconCpu, IconOpenAi, IconSber, IconSettings } from "../icons";
import type { SettingsCategory } from "../SettingsModal";

export type AsrMenuCoords = AnchoredPopoverCoords;

export interface LibraryContextMenuState {
  recording: RecordingSummary;
  x: number;
  y: number;
}

export interface AsrQuickMenuProps {
  open: boolean;
  coords: AsrMenuCoords | null;
  asrMenuRef: RefObject<HTMLDivElement>;
  asrItemRefs: MutableRefObject<Array<HTMLButtonElement | null>>;
  installedAsrModels: readonly ModelInfo[];
  activeEngine: AsrEngine;
  lang: string;
  view: DesktopViewState;
  s: UiStrings["sidebar"];
  selectionLocked: boolean;
  onUpdateSettings: (settings: AppSettings) => Promise<boolean | void>;
  onOpenSettings: (category?: SettingsCategory) => void;
  onClose: () => void;
}

export function AsrQuickMenu({
  open,
  coords,
  asrMenuRef,
  asrItemRefs,
  installedAsrModels,
  activeEngine,
  lang,
  view,
  s,
  selectionLocked,
  onUpdateSettings,
  onOpenSettings,
  onClose,
}: AsrQuickMenuProps) {
  asrItemRefs.current.length = installedAsrModels.length + 1;

  useEffect(() => {
    if (!open || !coords) return;
    const timer = window.setTimeout(() => {
      const items = asrItemRefs.current.filter(
        (el): el is HTMLButtonElement => el !== null && !el.disabled,
      );
      if (items.length === 0) return;
      const selected = items.find((el) => el.getAttribute("aria-checked") === "true");
      (selected ?? items[0])?.focus();
    }, 0);
    return () => window.clearTimeout(timer);
  }, [open, coords !== null, asrItemRefs]);

  if (!open || !coords) return null;
  return createPortal(
    <div
      ref={asrMenuRef}
      className="quick-menu"
      role="menu"
      aria-label={s.asrMenuLabel}
      style={
        {
          "--quick-menu-top":
            coords.top !== undefined ? `${coords.top}px` : "auto",
          "--quick-menu-bottom":
            coords.bottom !== undefined ? `${coords.bottom}px` : "auto",
          "--quick-menu-left": `${coords.left}px`,
          "--quick-menu-width": `${coords.width}px`,
          maxHeight: `${Math.max(120, coords.maxHeight)}px`,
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
              activeEngine === model.engine && view.settings.model_id === model.id;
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
                  onClose();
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
                <span className="quick-menu__item-label">{model.name}</span>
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
          onClose();
          onOpenSettings("speech");
        }}
      >
        <IconSettings />
        <span>{s.asrOpenSettings}</span>
      </button>
    </div>,
    document.body,
  );
}

export interface RecordingContextMenuProps {
  contextMenu: LibraryContextMenuState | null;
  contextMenuRef: RefObject<HTMLDivElement>;
  view: DesktopViewState;
  s: UiStrings["sidebar"];
  deleteArmed: boolean;
  setDeleteArmed: (armed: boolean) => void;
  onBeginRename: (recording: RecordingSummary) => void;
  onSetProject?: (conversationId: string, projectId: string | null) => void;
  onAnalyzeRecording?: (conversationId: string) => void;
  onCopyTranscript?: (conversationId: string) => void;
  onOpenFolder?: (conversationId: string) => void;
  onDeleteRecording: (conversationId: string) => void;
  onClose: () => void;
}

export function RecordingContextMenu({
  contextMenu,
  contextMenuRef,
  view,
  s,
  deleteArmed,
  setDeleteArmed,
  onBeginRename,
  onSetProject,
  onAnalyzeRecording,
  onCopyTranscript,
  onOpenFolder,
  onDeleteRecording,
  onClose,
}: RecordingContextMenuProps) {
  const [coords, setCoords] = useState<{ left: number; top: number } | null>(null);

  useLayoutEffect(() => {
    if (contextMenu === null) {
      setCoords(null);
      return;
    }
    const clampPosition = () => {
      const el = contextMenuRef.current;
      const pad = 8;
      const width = el ? el.getBoundingClientRect().width : 200;
      const height = el ? el.getBoundingClientRect().height : 220;
      let left = contextMenu.x;
      let top = contextMenu.y;
      if (left + width > window.innerWidth - pad) {
        left = Math.max(pad, contextMenu.x - width);
      }
      if (left + width > window.innerWidth - pad) {
        left = Math.max(pad, window.innerWidth - width - pad);
      }
      if (left < pad) left = pad;

      if (top + height > window.innerHeight - pad) {
        top = Math.max(pad, contextMenu.y - height);
      }
      if (top + height > window.innerHeight - pad) {
        top = Math.max(pad, window.innerHeight - height - pad);
      }
      if (top < pad) top = pad;

      setCoords((prev) =>
        prev && prev.left === left && prev.top === top ? prev : { left, top },
      );
    };
    clampPosition();
    window.addEventListener("resize", clampPosition);
    return () => window.removeEventListener("resize", clampPosition);
  }, [contextMenu, contextMenuRef, deleteArmed]);

  useEffect(() => {
    if (contextMenu === null) return;
    const el = contextMenuRef.current;
    const first = el?.querySelector<HTMLButtonElement>('[role="menuitem"]:not([disabled])');
    first?.focus();
  }, [contextMenu, contextMenuRef, deleteArmed]);

  if (contextMenu === null) return null;

  const handleMenuKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    const el = contextMenuRef.current;
    if (!el) return;
    const items = Array.from(
      el.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not([disabled])'),
    );
    if (items.length === 0) return;
    const idx = items.indexOf(document.activeElement as HTMLButtonElement);
    if (event.key === "ArrowDown") {
      event.preventDefault();
      items[(idx + 1) % items.length]?.focus();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      items[(idx - 1 + items.length) % items.length]?.focus();
    } else if (event.key === "Home") {
      event.preventDefault();
      items[0]?.focus();
    } else if (event.key === "End") {
      event.preventDefault();
      items[items.length - 1]?.focus();
    }
  };

  return createPortal(
    <div
      ref={contextMenuRef}
      className="library-context-menu"
      role="menu"
      onKeyDown={handleMenuKeyDown}
      style={
        {
          "--context-menu-x": `${coords?.left ?? contextMenu.x}px`,
          "--context-menu-y": `${coords?.top ?? contextMenu.y}px`,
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
              onClose();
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
            onClick={() => onBeginRename(contextMenu.recording)}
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
                onClose();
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
                onClose();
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
                onClose();
                onOpenFolder(id);
              }}
            >
              {s.revealFolderAction}
            </button>
          )}
          {onSetProject && (view.settings.ai.project_rules?.length ?? 0) > 0 && (
            <div className="library-context-menu__project">
              <span className="library-context-menu__prompt">{s.setProjectAction}</span>
              <div className="library-context-menu__project-pills">
                <button
                  type="button"
                  className={!contextMenu.recording.project_id ? "is-active" : ""}
                  onClick={() => {
                    onSetProject(contextMenu.recording.conversation_id, null);
                    onClose();
                  }}
                >
                  —
                </button>
                {(view.settings.ai.project_rules ?? []).map((rule) => (
                  <button
                    key={rule.id}
                    type="button"
                    className={
                      contextMenu.recording.project_id === rule.id ? "is-active" : ""
                    }
                    onClick={() => {
                      onSetProject(contextMenu.recording.conversation_id, rule.id);
                      onClose();
                    }}
                  >
                    {rule.name}
                  </button>
                ))}
              </div>
            </div>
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
  );
}
