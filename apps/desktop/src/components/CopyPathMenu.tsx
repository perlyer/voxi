import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type FocusEvent,
  type KeyboardEvent,
} from "react";
import { createPortal } from "react-dom";

import {
  useAnchoredPopoverPosition,
  usePopoverDismiss,
} from "../hooks/useFloatingPopover";
import { getStrings } from "../i18n";
import type { ResultPathKind } from "../model";
import { IconCheck, IconPath } from "./icons";

const BASE_KINDS: readonly ResultPathKind[] = [
  "markdown",
  "json",
  "microphone",
  "system",
  "folder",
];

const WITH_ANALYSIS_KINDS: readonly ResultPathKind[] = [
  "markdown",
  "json",
  "analysis_md",
  "analysis_json",
  "microphone",
  "system",
  "folder",
];

export interface CopyPathMenuProps {
  disabled: boolean;
  flashKey: number;
  hasAnalysis?: boolean;
  uiLanguage?: string;
  onSelect: (kind: ResultPathKind) => void;
}

export function CopyPathMenu({
  disabled,
  flashKey,
  hasAnalysis = false,
  uiLanguage,
  onSelect,
}: CopyPathMenuProps) {
  const kinds = hasAnalysis ? WITH_ANALYSIS_KINDS : BASE_KINDS;
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const [copied, setCopied] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const choiceRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const menuId = useId();

  const initialFlashRef = useRef(flashKey);

  useEffect(() => {
    if (flashKey <= 0 || flashKey === initialFlashRef.current) return;
    initialFlashRef.current = flashKey;
    setCopied(true);
    const timer = window.setTimeout(() => setCopied(false), 1_600);
    return () => window.clearTimeout(timer);
  }, [flashKey]);

  useEffect(() => {
    if (open) choiceRefs.current[active]?.focus();
  }, [open, active]);

  const dismiss = useCallback(() => setOpen(false), []);
  const dismissRefs = useMemo(() => [buttonRef, menuRef], []);
  usePopoverDismiss({
    open,
    refs: dismissRefs,
    onClose: dismiss,
    eventType: "pointerdown",
    eventTarget: "document",
    focusOnEscapeRef: buttonRef,
  });

  const coords = useAnchoredPopoverPosition({
    open,
    triggerRef: buttonRef,
    popoverRef: menuRef,
    onDetach: dismiss,
    align: "right",
    minWidth: 220,
    flipThreshold: kinds.length * 34 + 10,
    maxHeight: 360,
    pad: 8,
    gap: 6,
    measurePopoverSize: true,
    repositionKey: kinds.length,
  });

  const close = () => {
    setOpen(false);
    buttonRef.current?.focus();
  };

  const choose = (kind: ResultPathKind) => {
    close();
    onSelect(kind);
  };

  const onMenuKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      close();
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive((index) => (index + 1) % kinds.length);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive((index) => (index + kinds.length - 1) % kinds.length);
    } else if (event.key === "Home") {
      event.preventDefault();
      setActive(0);
    } else if (event.key === "End") {
      event.preventDefault();
      setActive(kinds.length - 1);
    }
  };

  const onFocusLeave = (event: FocusEvent<HTMLElement>) => {
    const next = event.relatedTarget;
    if (
      open &&
      next instanceof Node &&
      !rootRef.current?.contains(next) &&
      !menuRef.current?.contains(next)
    ) {
      setOpen(false);
    }
  };

  const s = getStrings(uiLanguage).transcript;
  const label = copied ? s.copied : s.copyPathLabel;

  return (
    <div className="copy-path-menu" ref={rootRef} onBlur={onFocusLeave}>
      <button
        ref={buttonRef}
        type="button"
        className={`transcript-icon-btn${copied ? " is-copied" : ""}`}
        aria-label={label}
        data-tooltip={open ? undefined : label}
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        disabled={disabled}
        onClick={() => {
          setActive(0);
          setOpen((value) => !value);
        }}
      >
        <span className="transcript-icon-swap" aria-hidden="true">
          <span className="transcript-icon-swap__copy">
            <IconPath />
          </span>
          <span className="transcript-icon-swap__check">
            <IconCheck />
          </span>
        </span>
      </button>
      {open &&
        createPortal(
          <div
            ref={menuRef}
            id={menuId}
            role="menu"
            aria-label={s.copyPathMenuLabel}
            className="copy-path-menu__list"
            style={{
              left: `${coords?.left ?? 8}px`,
              top: coords?.top !== undefined ? `${coords.top}px` : undefined,
              bottom:
                coords?.bottom !== undefined ? `${coords.bottom}px` : undefined,
              maxHeight:
                coords?.maxHeight !== undefined ? `${coords.maxHeight}px` : undefined,
            }}
            onKeyDown={onMenuKeyDown}
            onBlur={onFocusLeave}
          >
            {kinds.map((kind, index) => (
              <button
                key={kind}
                ref={(node) => {
                  choiceRefs.current[index] = node;
                }}
                type="button"
                role="menuitem"
                tabIndex={index === active ? 0 : -1}
                className="copy-path-menu__item"
                onClick={() => choose(kind)}
              >
                {s.copyPathChoices[kind]}
              </button>
            ))}
          </div>,
          document.body,
        )}
    </div>
  );
}
