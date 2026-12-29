import {
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import { createPortal } from "react-dom";

import { isTriggerOutOfView, usePopoverDismiss } from "../hooks/useFloatingPopover";
import { getStrings } from "../i18n";
import { IconCheck, IconChevronRight } from "./icons";

export interface SelectOption {
  value: string;
  label: string;
}

export interface SelectMenuProps {
  id?: string;
  ariaLabel?: string;
  value: string;
  options: readonly SelectOption[];
  searchable?: boolean;
  searchPlaceholder?: string;
  emptyLabel?: string;
  uiLanguage?: string;
  onChange: (value: string) => void;
}


interface PopoverCoords {
  left: number;
  width: number;
  maxWidth: number;
  top?: number;
  bottom?: number;
  maxHeight: number;
}

export function SelectMenu({
  id,
  ariaLabel,
  value,
  options,
  searchable = false,
  searchPlaceholder = "Search…",
  emptyLabel,
  uiLanguage,
  onChange,
}: SelectMenuProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [highlightedIndex, setHighlightedIndex] = useState(0);
  const [coords, setCoords] = useState<PopoverCoords | null>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const optionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const listboxId = useId();

  const selectedOption = options.find((o) => o.value === value) ?? options[0];

  const filteredOptions = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!searchable || q.length === 0) {
      return options;
    }
    return options.filter(
      (opt) =>
        opt.label.toLowerCase().includes(q) ||
        opt.value.toLowerCase().includes(q),
    );
  }, [options, query, searchable]);

  const resolvedEmptyLabel =
    emptyLabel ??
    getStrings(
      uiLanguage ??
        (typeof document !== "undefined" ? document.documentElement.lang : "en"),
    ).noSearchResultsShort;

  const updatePosition = (closeIfDetached = false) => {
    const el = triggerRef.current;
    if (!el) return;
    if (closeIfDetached && isTriggerOutOfView(el)) {
      setOpen(false);
      return;
    }
    const rect = el.getBoundingClientRect();
    const spaceBelow = Math.max(0, window.innerHeight - rect.bottom - 12);
    const spaceAbove = Math.max(0, rect.top - 12);
    const viewportMax = Math.max(160, window.innerWidth - 16);
    const width = Math.min(viewportMax, Math.max(rect.width, 220));
    const left = Math.max(
      8,
      Math.min(rect.left, window.innerWidth - width - 8),
    );
    const maxWidth = Math.max(
      width,
      Math.min(viewportMax, window.innerWidth - left - 8),
    );
    const openUpward = spaceBelow < 190 && spaceAbove > spaceBelow;

    if (openUpward) {
      setCoords({
        left,
        width,
        maxWidth,
        bottom: window.innerHeight - rect.top + 6,
        maxHeight: Math.min(280, Math.max(0, spaceAbove)),
      });
    } else {
      setCoords({
        left,
        width,
        maxWidth,
        top: rect.bottom + 6,
        maxHeight: Math.min(280, Math.max(0, spaceBelow)),
      });
    }
  };

  useEffect(() => {
    if (!open) {
      setQuery("");
      return;
    }
    updatePosition(false);
    let focusTimer = 0;
    if (searchable) {
      focusTimer = window.setTimeout(() => searchInputRef.current?.focus(), 0);
    }



    const handleScroll = (event: Event) => {
      if (listRef.current && event.target instanceof Node && listRef.current.contains(event.target)) {
        return;
      }
      updatePosition(true);
    };

    const handleResize = () => updatePosition(true);

    window.addEventListener("resize", handleResize);
    window.addEventListener("scroll", handleScroll, true);
    return () => {
      if (focusTimer) window.clearTimeout(focusTimer);
      window.removeEventListener("resize", handleResize);
      window.removeEventListener("scroll", handleScroll, true);
    };
  }, [open, searchable]);

  const closeMenu = useCallback(() => setOpen(false), []);
  const popoverRefs = useMemo(() => [triggerRef, listRef], []);
  usePopoverDismiss({
    open,
    refs: popoverRefs,
    onClose: closeMenu,
    eventType: "mousedown",
    eventTarget: "window",
    handleEscape: false,
  });

  useEffect(() => {
    if (!open) return;
    const idx = filteredOptions.findIndex((o) => o.value === value);
    setHighlightedIndex(idx >= 0 ? idx : 0);
  }, [open, filteredOptions, value]);

  useEffect(() => {
    if (!open) return;
    optionRefs.current[highlightedIndex]?.scrollIntoView?.({
      block: "nearest",
    });
  }, [open, highlightedIndex, filteredOptions.length]);

  useEffect(() => {
    if (!open) return;
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        setOpen(false);
        triggerRef.current?.focus();
      } else if (event.key === "Tab") {
        event.preventDefault();
        event.stopPropagation();
        setOpen(false);
        triggerRef.current?.focus();
      } else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        if (filteredOptions.length === 0) return;
        const delta = event.key === "ArrowDown" ? 1 : -1;
        setHighlightedIndex(
          (prev) => (prev + delta + filteredOptions.length) % filteredOptions.length,
        );
      } else if (event.key === "Enter") {
        event.preventDefault();
        event.stopPropagation();
        const chosen = filteredOptions[highlightedIndex] ?? filteredOptions[0];
        if (chosen) {
          onChange(chosen.value);
        }
        setOpen(false);
        triggerRef.current?.focus();
      }
    };

    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [open, filteredOptions, highlightedIndex, onChange]);

  return (
    <>
      <button
        ref={triggerRef}
        id={id}
        type="button"
        role="combobox"
        aria-label={ariaLabel}
        aria-expanded={open}
        aria-haspopup="listbox"
        aria-controls={open ? listboxId : undefined}
        aria-activedescendant={
          open && filteredOptions[highlightedIndex]
            ? `${listboxId}-opt-${highlightedIndex}`
            : undefined
        }
        className={`select-menu__trigger${open ? " is-open" : ""}`}
        title={selectedOption?.label ?? ""}
        onClick={() => setOpen((prev) => !prev)}
      >
        <span className="select-menu__value">{selectedOption?.label ?? ""}</span>
        <span className="select-menu__chevron" aria-hidden="true">
          <IconChevronRight />
        </span>
      </button>

      {open &&
        coords !== null &&
        createPortal(
          <div
            ref={listRef}
            id={listboxId}
            className="select-menu__popover"
            role="listbox"
            aria-label={ariaLabel}
            style={
              {
                left: `${coords.left}px`,
                width: `${coords.width}px`,
                maxWidth: `${coords.maxWidth}px`,
                maxHeight: `${coords.maxHeight}px`,
                top: coords.top !== undefined ? `${coords.top}px` : undefined,
                bottom:
                  coords.bottom !== undefined
                    ? `${coords.bottom}px`
                    : undefined,
              } as CSSProperties
            }
          >
            {searchable && (
              <div className="select-menu__search-wrap">
                <input
                  ref={searchInputRef}
                  type="text"
                  className="select-menu__search"
                  aria-label={searchPlaceholder}
                  placeholder={searchPlaceholder}
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                />
              </div>
            )}
            {filteredOptions.length === 0 && (
              <div className="select-menu__empty" role="status">
                {resolvedEmptyLabel}
              </div>
            )}
            {filteredOptions.map((option, idx) => {
              const selected = option.value === value;
              const highlighted = idx === highlightedIndex;
              return (
                <button
                  key={option.value}
                  id={`${listboxId}-opt-${idx}`}
                  ref={(el) => {
                    optionRefs.current[idx] = el;
                  }}
                  type="button"
                  role="option"
                  aria-selected={selected}
                  title={option.label}
                  className={`select-menu__option${selected ? " is-selected" : ""}${highlighted ? " is-highlighted" : ""}`}
                  onMouseEnter={() => setHighlightedIndex(idx)}
                  onClick={() => {
                    onChange(option.value);
                    setOpen(false);
                    triggerRef.current?.focus();
                  }}
                >
                  <span className="select-menu__option-label">
                    {option.label}
                  </span>
                  {selected && (
                    <span className="select-menu__check" aria-hidden="true">
                      <IconCheck />
                    </span>
                  )}
                </button>
              );
            })}
          </div>,
          document.body,
        )}
    </>
  );
}
