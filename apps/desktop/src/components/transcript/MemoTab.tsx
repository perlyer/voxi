import { useEffect, useRef, useState } from "react";

import { handleTabListKeyDown } from "../../hooks/useTabListKeys";
import type { UiStrings } from "../../i18n";
import { IconCheck, IconSparkles } from "../icons";
import { MarkdownView } from "../MarkdownView";

export interface MemoTabProps {
  userNotes: string;
  aiConfigured: boolean;
  analyzing: boolean;
  hasTurns: boolean;
  s: UiStrings["transcript"];
  onSave: (markdown: string) => Promise<boolean> | void;
  onEnhance?: () => void;
  onOpenAiSettings: () => void;
  onJumpTimestamp: (ms: number) => void;
}

export function MemoTab({
  userNotes,
  aiConfigured,
  analyzing,
  hasTurns,
  s,
  onSave,
  onEnhance,
  onOpenAiSettings,
  onJumpTimestamp,
}: MemoTabProps) {
  const [draft, setDraft] = useState(userNotes);
  const [mode, setMode] = useState<"edit" | "preview">(() =>
    userNotes.trim().length > 0 ? "preview" : "edit",
  );
  const [savedFlash, setSavedFlash] = useState(false);
  const [saving, setSaving] = useState(false);
  const lastSyncedRef = useRef(userNotes);
  const draftRef = useRef(draft);
  draftRef.current = draft;
  const flashTimerRef = useRef<number | null>(null);
  const inFlightSaveRef = useRef<{
    text: string;
    promise: Promise<boolean>;
  } | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (flashTimerRef.current !== null) {
        window.clearTimeout(flashTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    const isDirty = draftRef.current !== lastSyncedRef.current;
    if (!isDirty || userNotes === draftRef.current) {
      setDraft(userNotes);
      draftRef.current = userNotes;
      lastSyncedRef.current = userNotes;
    } else if (userNotes !== lastSyncedRef.current) {
      // Track backend value without clobbering unsaved local edits
      lastSyncedRef.current = userNotes;
    }
  }, [userNotes]);

  const dirty = draft !== userNotes;

  const saveMarkdown = async (text: string): Promise<boolean> => {
    const active = inFlightSaveRef.current;
    if (active) {
      if (active.text === text) {
        return active.promise;
      }
      await active.promise;
    }
    if (text === lastSyncedRef.current && text === userNotes) {
      return true;
    }
    setSaving(true);
    const entry: { text: string; promise: Promise<boolean> } = {
      text,
      promise: Promise.resolve(true),
    };
    const promise = Promise.resolve(onSave(text))
      .then((res) => {
        const ok = res !== false;
        if (ok) {
          lastSyncedRef.current = text;
          if (mountedRef.current) {
            setSavedFlash(true);
            if (flashTimerRef.current !== null) {
              window.clearTimeout(flashTimerRef.current);
            }
            flashTimerRef.current = window.setTimeout(() => {
              flashTimerRef.current = null;
              if (mountedRef.current) setSavedFlash(false);
            }, 1_600);
          }
        }
        return ok;
      })
      .finally(() => {
        if (inFlightSaveRef.current === entry) {
          inFlightSaveRef.current = null;
        }
        if (mountedRef.current) {
          setSaving(false);
        }
      });
    entry.promise = promise;
    inFlightSaveRef.current = entry;
    return promise;
  };

  const handleSave = async () => {
    if (!dirty || saving) return;
    await saveMarkdown(draft);
  };

  return (
    <div className="memo-tab">
      <div className="memo-tab__toolbar">
        <div
          className="memo-tab__modes"
          role="tablist"
          onKeyDown={(e) => handleTabListKeyDown(e)}
        >
          <button
            type="button"
            role="tab"
            aria-selected={mode === "edit"}
            className={`pill-btn pill-btn--sm${mode === "edit" ? " is-active" : ""}`}
            onClick={() => setMode("edit")}
          >
            {s.memoEditBtn}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={mode === "preview"}
            className={`pill-btn pill-btn--sm${mode === "preview" ? " is-active" : ""}`}
            onClick={() => setMode("preview")}
          >
            {s.memoPreviewBtn}
          </button>
        </div>

        <div className="memo-tab__actions">
          {(dirty || savedFlash) && (
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              disabled={!dirty || saving}
              onClick={() => void handleSave()}
            >
              {savedFlash && !dirty && <IconCheck />}
              <span>{savedFlash && !dirty ? s.memoSaved : s.memoSaveBtn}</span>
            </button>
          )}
          <button
            type="button"
            className="btn btn--primary btn--compact"
            disabled={analyzing || draft.trim().length === 0 || (aiConfigured && !hasTurns)}
            onClick={() => {
              if (!aiConfigured) {
                onOpenAiSettings();
                return;
              }
              if (dirty || inFlightSaveRef.current !== null) {
                void saveMarkdown(draft).then((ok) => {
                  if (ok && mountedRef.current) onEnhance?.();
                });
                return;
              }
              onEnhance?.();
            }}
          >
            <IconSparkles />
            <span>{s.memoEnhanceBtn}</span>
          </button>
        </div>
      </div>

      {mode === "edit" ? (
        <textarea
          className="memo-tab__editor"
          aria-label={s.tabMemo}
          placeholder={s.memoPlaceholder}
          value={draft}
          onChange={(e) => setDraft(e.currentTarget.value)}
          onBlur={() => {
            if (draft !== lastSyncedRef.current) void saveMarkdown(draft);
          }}
        />
      ) : draft.trim().length === 0 ? (
        <div className="memo-tab__empty">
          <p>{s.memoEmptyHint}</p>
          <button
            type="button"
            className="btn btn--ghost btn--compact"
            onClick={() => setMode("edit")}
          >
            {s.memoEditBtn}
          </button>
        </div>
      ) : (
        <div className="memo-tab__preview analysis-md-body">
          <MarkdownView
            markdown={draft}
            onJumpTimestamp={onJumpTimestamp}
            sectionIdPrefix="memo"
          />
        </div>
      )}
    </div>
  );
}
