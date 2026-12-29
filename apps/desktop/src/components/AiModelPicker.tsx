import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { isTriggerOutOfView, usePopoverDismiss } from "../hooks/useFloatingPopover";
import { handleTabListKeyDown } from "../hooks/useTabListKeys";
import { createPortal } from "react-dom";

import {
  applyAiProviderAndModel,
  listAvailableAiProviders,
  resolveAiProviderIcon,
  type AvailableAiProviderEntry,
} from "../aiProviders";
import { getStrings } from "../i18n";
import type { AiSettings } from "../model";
import { IconCheck, IconSettings } from "./icons";

export interface AiModelPickerProps {
  ai: AiSettings;
  appleIntelligenceAvailable?: boolean;
  uiLanguage?: string;
  ariaLabel?: string;
  disabled?: boolean;
  align?: "left" | "right";
  openUpward?: boolean;
  onSelectAi: (nextAi: AiSettings) => void;
  onManageProviders?: () => void;
}

export function AiModelPicker({
  ai,
  appleIntelligenceAvailable = false,
  uiLanguage,
  ariaLabel,
  disabled = false,
  align = "left",
  openUpward = false,
  onSelectAi,
  onManageProviders,
}: AiModelPickerProps) {
  const strings = getStrings(uiLanguage);
  const s = strings.settings;
  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState("");
  const [highlightedIndex, setHighlightedIndex] = useState(0);
  const [activeTabKey, setActiveTabKey] = useState<string>("");
  const [coords, setCoords] = useState<{
    top?: number;
    bottom?: number;
    left: number;
    minWidth: number;
    maxHeight: number;
  } | null>(null);

  const triggerRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);

  const providers = useMemo(
    () => listAvailableAiProviders(ai, appleIntelligenceAvailable),
    [ai, appleIntelligenceAvailable],
  );

  const currentProvider = useMemo(
    () => providers.find((p) => p.isActive) ?? providers[0] ?? null,
    [providers],
  );

  const selectedProvider: AvailableAiProviderEntry | null = useMemo(
    () =>
      providers.find((p) => p.key === activeTabKey) ?? currentProvider ?? null,
    [providers, activeTabKey, currentProvider],
  );

  useEffect(() => {
    if (!open) return;
    setActiveTabKey(currentProvider?.key ?? "");
    setSearch("");
    setHighlightedIndex(0);
    const timer = window.setTimeout(() => searchRef.current?.focus(), 0);
    return () => window.clearTimeout(timer);
  }, [open, currentProvider?.key]);

  useLayoutEffect(() => {
    if (!open || !triggerRef.current) return;
    const updatePosition = (closeIfDetached = false) => {
      const el = triggerRef.current;
      if (!el) return;
      if (closeIfDetached && isTriggerOutOfView(el)) {
        setOpen(false);
        return;
      }
      const rect = el.getBoundingClientRect();
      const viewportMaxW = Math.max(200, window.innerWidth - 24);
      const menuWidth = Math.min(viewportMaxW, Math.max(rect.width, 280));
      const maxLeft = Math.max(12, window.innerWidth - menuWidth - 12);
      const rawLeft = align === "right" ? rect.right - menuWidth : rect.left;
      const clampedLeft = Math.min(Math.max(12, rawLeft), maxLeft);
      const spaceAbove = Math.max(0, rect.top - 12);
      const spaceBelow = Math.max(0, window.innerHeight - rect.bottom - 12);
      const preferUp =
        (openUpward && (spaceAbove >= 220 || spaceAbove >= spaceBelow)) ||
        (!openUpward && spaceBelow < 260 && spaceAbove > spaceBelow);
      const availSpace = preferUp ? spaceAbove : spaceBelow;
      const maxHeight = Math.min(340, Math.max(0, availSpace));
      if (preferUp) {
        setCoords({
          bottom: window.innerHeight - rect.top + 6,
          left: clampedLeft,
          minWidth: menuWidth,
          maxHeight,
        });
      } else {
        setCoords({
          top: rect.bottom + 6,
          left: clampedLeft,
          minWidth: menuWidth,
          maxHeight,
        });
      }
    };
    const handleScroll = (event: Event) => {
      if (menuRef.current && event.target instanceof Node && menuRef.current.contains(event.target)) {
        return;
      }
      updatePosition(true);
    };
    const handleResize = () => updatePosition(true);
    updatePosition(false);
    window.addEventListener("resize", handleResize);
    window.addEventListener("scroll", handleScroll, true);
    return () => {
      window.removeEventListener("resize", handleResize);
      window.removeEventListener("scroll", handleScroll, true);
    };
  }, [open, align, openUpward]);

  const filteredModels = useMemo(() => {
    if (!selectedProvider) return [];
    const q = search.trim().toLowerCase();
    if (!q) return selectedProvider.models;
    return selectedProvider.models.filter((m) => m.toLowerCase().includes(q));
  }, [selectedProvider, search]);

  useEffect(() => {
    setHighlightedIndex(0);
  }, [activeTabKey, search, open]);

  const pickerRefs = useMemo(() => [menuRef, triggerRef], []);
  const closePicker = useCallback(() => setOpen(false), []);
  usePopoverDismiss({
    open,
    refs: pickerRefs,
    onClose: closePicker,
    eventType: "mousedown",
    eventTarget: "document",
    handleEscape: false,
  });

  useEffect(() => {
    if (!open) return;

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setOpen(false);
        triggerRef.current?.focus();
      } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        if (filteredModels.length === 0) return;
        e.preventDefault();
        const delta = e.key === "ArrowDown" ? 1 : -1;
        setHighlightedIndex(
          (prev) => (prev + delta + filteredModels.length) % filteredModels.length,
        );
      } else if (e.key === "Enter" && selectedProvider && filteredModels.length > 0) {
        const targetEl = e.target instanceof Element ? e.target : null;
        if (
          targetEl?.closest(
            ".ai-model-picker-provider-tab, .ai-model-picker-manage-btn",
          )
        ) {
          return;
        }
        e.preventDefault();
        e.stopPropagation();
        const modelId = filteredModels[highlightedIndex] ?? filteredModels[0];
        if (modelId) {
          onSelectAi(applyAiProviderAndModel(ai, selectedProvider, modelId));
          setOpen(false);
          triggerRef.current?.focus();
        }
      }
    };
    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("keydown", onKeyDown, true);
    };
  }, [open, filteredModels, highlightedIndex, selectedProvider, ai, onSelectAi]);

  const triggerIcon = resolveAiProviderIcon(ai.provider, ai.base_url, ai.model);
  const triggerLabel =
    ai.provider === "apple_intelligence"
      ? "Apple Intelligence"
      : ai.model.trim() || currentProvider?.label || "AI";

  return (
    <>
      <button
        ref={triggerRef}
        type="button"
        role="combobox"
        className={`ai-model-picker-trigger${open ? " is-open" : ""}`}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-label={ariaLabel ?? s.aiModelLabel}
        disabled={disabled || providers.length === 0}
        onClick={() => setOpen((v) => !v)}
      >
        <span className="ai-model-picker-trigger__icon" aria-hidden="true">
          {triggerIcon}
        </span>
        <span className="ai-model-picker-trigger__label">{triggerLabel}</span>
        <svg
          className="ai-model-picker-trigger__caret"
          viewBox="0 0 12 12"
          width="12"
          height="12"
          aria-hidden="true"
        >
          <path
            d="M3 4.5 L6 7.5 L9 4.5"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.5"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      </button>

      {open &&
        coords &&
        createPortal(
          <div
            ref={menuRef}
            className="ai-model-picker-popover"
            role="dialog"
            aria-label={s.aiModelLabel}
            style={{
              position: "fixed",
              top: coords.top,
              bottom: coords.bottom,
              left: coords.left,
              minWidth: coords.minWidth,
              maxHeight: coords.maxHeight,
            }}
          >
            {providers.length > 1 && (
              <div
                className="ai-model-picker-providers"
                role="tablist"
                aria-label={s.aiProviderLabel}
                onKeyDown={(e) => handleTabListKeyDown(e)}
              >
                {providers.map((p) => (
                  <button
                    key={p.key}
                    type="button"
                    role="tab"
                    aria-selected={selectedProvider?.key === p.key}
                    className={`ai-model-picker-provider-tab${
                      selectedProvider?.key === p.key ? " is-active" : ""
                    }`}
                    onClick={() => {
                      setActiveTabKey(p.key);
                      setSearch("");
                    }}
                  >
                    <span className="ai-model-picker-provider-tab__icon" aria-hidden="true">
                      {p.icon}
                    </span>
                    <span>{p.label}</span>
                  </button>
                ))}
              </div>
            )}

            {selectedProvider && selectedProvider.models.length > 6 && (
              <div className="ai-model-picker-search">
                <input
                  ref={searchRef}
                  type="text"
                  aria-label={s.aiModelSearchPlaceholder}
                  placeholder={s.aiModelSearchPlaceholder}
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                />
              </div>
            )}

            <div className="ai-model-picker-list" role="listbox">
              {selectedProvider && filteredModels.length === 0 && (
                <div className="select-menu__empty" role="status">
                  {strings.noSearchResultsShort}
                </div>
              )}
              {selectedProvider &&
                filteredModels.map((modelId, idx) => {
                  const isCurrent =
                    selectedProvider.isActive &&
                    (selectedProvider.provider === "apple_intelligence" ||
                      ai.model.trim() === modelId);
                  const isHighlighted = idx === highlightedIndex;
                  return (
                    <button
                      key={`${selectedProvider.key}:${modelId}`}
                      type="button"
                      role="option"
                      aria-selected={isCurrent}
                      className={`ai-model-picker-option${
                        isCurrent ? " is-selected" : ""
                      }${isHighlighted ? " is-highlighted" : ""}`}
                      onMouseEnter={() => setHighlightedIndex(idx)}
                      onClick={() => {
                        onSelectAi(
                          applyAiProviderAndModel(ai, selectedProvider, modelId),
                        );
                        setOpen(false);
                        triggerRef.current?.focus();
                      }}
                    >
                      <span className="ai-model-picker-option__label">
                        {modelId}
                      </span>
                      {isCurrent && (
                        <span className="ai-model-picker-option__check" aria-hidden="true">
                          <IconCheck />
                        </span>
                      )}
                    </button>
                  );
                })}
            </div>

            {onManageProviders && (
              <div className="ai-model-picker-foot">
                <button
                  type="button"
                  className="ai-model-picker-manage-btn"
                  onClick={() => {
                    setOpen(false);
                    onManageProviders();
                  }}
                >
                  <IconSettings />
                  <span>{s.aiManageProvidersBtn}</span>
                </button>
              </div>
            )}
          </div>,
          document.body,
        )}
    </>
  );
}
