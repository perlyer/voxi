import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { exportAiNotes, exportObsidian, pickExportFolder } from "../../api";
import type { PendingAction } from "../../hooks/useDesktopState";
import { handleTabListKeyDown } from "../../hooks/useTabListKeys";
import type { UiStrings } from "../../i18n";
import {
  formatMmSs,
  type AiProjectRule,
  type AiSettings,
  type AiTemplate,
  type AnalysisNoteV1,
  type AnalysisPreset,
  type AnalysisV1,
  type TranscriptTurn,
} from "../../model";
import { AiModelPicker } from "../AiModelPicker";
import {
  MarkdownView,
  countMarkdownTasks,
  extractMarkdownHeadings,
  toggleMarkdownTaskLine,
} from "../MarkdownView";
import {
  IconCheck,
  IconCopy,
  IconExport,
  IconRefresh,
} from "../icons";
import { AnalysisRunnerPanel } from "./AnalysisRunnerPanel";
import {
  AnalysisLoader,
  findTurnIndexForTimestamp,
  formatLegacyAnalysisMarkdown,
  ScreenshotDeleteButton,
} from "./helpers";

export interface AnalysisTabProps {
  conversationId: string | null;
  recordingTitle: string | null;
  turns: readonly TranscriptTurn[];
  analysis: AnalysisV1 | null;
  notes: readonly AnalysisNoteV1[];
  resolvedTemplates: readonly AiTemplate[];
  matchedRule: AiProjectRule | null;
  effectiveExportFolder: string | null;
  aiConfigured: boolean;
  aiSettings?: AiSettings;
  appleIntelligenceAvailable: boolean;
  aiModel?: string;
  analyzing: boolean;
  analysisStage: string | null;
  analysisPreset: AnalysisPreset;
  activeDocId: string;
  setActiveDocId: (id: string) => void;
  pending: PendingAction;
  uiLanguage?: string;
  s: UiStrings["transcript"];
  onOpenSettings: (category?: "speech" | "screen" | "ai" | "templates") => void;
  onAnalyze: (preset?: AnalysisPreset) => void;
  onRunTemplates?: (
    templateIds: string[],
    customPrompt?: string | null,
    customTitle?: string | null,
  ) => void;
  onDeleteAiNote?: (noteId: string) => void;
  onUpdateAiNote?: (noteId: string, markdown: string) => Promise<boolean> | void;
  onSelectAi?: (nextAi: AiSettings) => void;
  onCancelAnalyze?: () => void;
  onCopyAnalysis: () => void;
  onCopyFullNote?: (noteId?: string) => void;
  onApplySuggestedTitle: (title: string) => void;
  onNoteTimestampClick: (ms: number) => void;
  onNotify?: (message: string, isError?: boolean) => void;
}

export function AnalysisTab({
  conversationId,
  recordingTitle,
  turns,
  analysis,
  notes,
  resolvedTemplates,
  matchedRule,
  effectiveExportFolder,
  aiConfigured,
  aiSettings,
  appleIntelligenceAvailable,
  aiModel,
  analyzing,
  analysisStage,
  analysisPreset,
  activeDocId,
  setActiveDocId,
  pending,
  uiLanguage,
  s,
  onOpenSettings,
  onAnalyze,
  onRunTemplates,
  onDeleteAiNote,
  onUpdateAiNote,
  onSelectAi,
  onCancelAnalyze,
  onCopyAnalysis,
  onCopyFullNote,
  onApplySuggestedTitle,
  onNoteTimestampClick,
  onNotify,
}: AnalysisTabProps) {
  const [runnerOpen, setRunnerOpen] = useState(false);
  const [selectedTemplateIds, setSelectedTemplateIds] = useState<string[]>(() => {
    const validIds = new Set(resolvedTemplates.map((t) => t.id));
    const fromRule = (matchedRule?.template_ids ?? []).filter((id) =>
      validIds.has(id),
    );
    if (fromRule.length > 0) return fromRule;
    const defaults = resolvedTemplates
      .filter((t) => t.run_by_default)
      .map((t) => t.id);
    if (defaults.length > 0) return defaults;
    return resolvedTemplates[0] ? [resolvedTemplates[0].id] : [];
  });
  const [customPrompt, setCustomPrompt] = useState("");
  const [customTitle, setCustomTitle] = useState("");
  const [editingNoteId, setEditingNoteId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState("");
  const [showUsedPrompt, setShowUsedPrompt] = useState(false);
  const [armedDeleteNoteId, setArmedDeleteNoteId] = useState<string | null>(null);
  const [copiedNote, setCopiedNote] = useState(false);
  const [savingNote, setSavingNote] = useState(false);
  const [exportingObsidian, setExportingObsidian] = useState(false);
  const [exportingNotes, setExportingNotes] = useState(false);
  const noteCopiedTimerRef = useRef<number | null>(null);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (noteCopiedTimerRef.current !== null) {
        window.clearTimeout(noteCopiedTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    setEditingNoteId(null);
    setEditDraft("");
  }, [conversationId]);

  useEffect(() => {
    if (!armedDeleteNoteId) return;
    const timer = window.setTimeout(() => setArmedDeleteNoteId(null), 3200);
    return () => window.clearTimeout(timer);
  }, [armedDeleteNoteId]);

  useEffect(() => {
    const validIds = new Set(resolvedTemplates.map((t) => t.id));
    setSelectedTemplateIds((prev) => {
      const kept = prev.filter((id) => validIds.has(id));
      if (kept.length > 0) return kept;
      const defaults = resolvedTemplates
        .filter((t) => t.run_by_default)
        .map((t) => t.id);
      if (defaults.length > 0) return defaults;
      return resolvedTemplates[0] ? [resolvedTemplates[0].id] : [];
    });
  }, [resolvedTemplates]);

  const legacyAnalysisMarkdown = useMemo(
    () => (analysis ? formatLegacyAnalysisMarkdown(analysis, s) : ""),
    [analysis, s],
  );

  const getTimestampPreview = useCallback(
    (ms: number): string | undefined => {
      const idx = findTurnIndexForTimestamp(turns, ms);
      if (idx < 0) return undefined;
      const turn = turns[idx];
      const text = turn.text.trim();
      const snippet = text.length > 140 ? `${text.slice(0, 140)}…` : text;
      return `[${formatMmSs(turn.start_ms)}] ${turn.speaker}: ${snippet}`;
    },
    [turns],
  );

  const toggleTemplateSelection = (id: string) => {
    setSelectedTemplateIds((prev) =>
      prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id],
    );
  };

  const handleRunSelectedTemplates = () => {
    if (!aiConfigured) {
      onOpenSettings("ai");
      return;
    }
    const cleanPrompt = customPrompt.trim();
    const cleanTitle = customTitle.trim();
    if (selectedTemplateIds.length === 0 && !cleanPrompt) return;
    if (onRunTemplates) {
      onRunTemplates(
        selectedTemplateIds,
        cleanPrompt || null,
        cleanTitle || null,
      );
    } else {
      onAnalyze(analysisPreset);
    }
    setCustomPrompt("");
    setCustomTitle("");
    setRunnerOpen(false);
  };

  const handleRunSingleTemplate = (templateId: string) => {
    if (!aiConfigured) {
      onOpenSettings("ai");
      return;
    }
    if (analyzing || turns.length === 0) return;
    if (onRunTemplates) {
      onRunTemplates([templateId], null, null);
    } else {
      onAnalyze(analysisPreset);
    }
    setRunnerOpen(false);
  };

  const handleSaveNoteEdit = async (noteId: string) => {
    const nextDraft = editDraft;
    if (!nextDraft.trim() || savingNote) return;
    if (!onUpdateAiNote) {
      setEditingNoteId(null);
      return;
    }
    setSavingNote(true);
    try {
      const ok = await Promise.resolve(onUpdateAiNote(noteId, nextDraft));
      if (!mountedRef.current) return;
      if (ok !== false) {
        setEditingNoteId(null);
        onNotify?.(s.templatesNoteSaved, false);
      }
    } catch (err) {
      if (mountedRef.current) {
        onNotify?.(err instanceof Error ? err.message : String(err), true);
      }
    } finally {
      if (mountedRef.current) {
        setSavingNote(false);
      }
    }
  };

  const handleExportNotes = async () => {
    if (!conversationId) return;
    setExportingNotes(true);
    try {
      let folder = effectiveExportFolder;
      if (!folder) {
        folder = await pickExportFolder();
        if (!folder) return;
      }
      const outDir = await exportAiNotes(conversationId, folder);
      onNotify?.(s.templatesExported(outDir), false);
    } catch (err) {
      onNotify?.(err instanceof Error ? err.message : String(err), true);
    } finally {
      setExportingNotes(false);
    }
  };

  const hasAnyDocs = notes.length > 0 || analysis !== null;
  const activeNote =
    activeDocId !== "legacy"
      ? notes.find((n) => n.id === activeDocId) ?? notes[0] ?? null
      : null;

  const displayMarkdown = hasAnyDocs
    ? activeNote
      ? activeNote.markdown
      : legacyAnalysisMarkdown
    : "";
  const isEditingActive = activeNote !== null && editingNoteId === activeNote.id;
  const sectionPrefix = `md-sec-${activeNote?.id ?? "legacy"}`;
  const docHeadings = useMemo(
    () =>
      displayMarkdown
        ? extractMarkdownHeadings(displayMarkdown, sectionPrefix).filter(
            (h) => h.level <= 2,
          )
        : [],
    [displayMarkdown, sectionPrefix],
  );
  const taskStats = useMemo(
    () =>
      displayMarkdown
        ? countMarkdownTasks(displayMarkdown)
        : { total: 0, done: 0 },
    [displayMarkdown],
  );

  if (analyzing && !hasAnyDocs) {
    return (
      <AnalysisLoader
        aiModel={aiModel}
        analysisStage={analysisStage}
        s={s}
        onCancelAnalyze={onCancelAnalyze}
      />
    );
  }

  if (!aiConfigured && !hasAnyDocs) {
    return (
      <div className="analysis-empty">
        <p className="analysis-empty__copy">{s.analysisEmptyCopy}</p>
        <button
          type="button"
          className="btn btn--primary"
          onClick={() => onOpenSettings("ai")}
        >
          {s.analysisSetupAction}
        </button>
      </div>
    );
  }

  const renderRunnerPanel = (standalone = false) => (
    <AnalysisRunnerPanel
      standalone={standalone}
      resolvedTemplates={resolvedTemplates}
      notes={notes}
      selectedTemplateIds={selectedTemplateIds}
      customTitle={customTitle}
      setCustomTitle={setCustomTitle}
      customPrompt={customPrompt}
      setCustomPrompt={setCustomPrompt}
      analyzing={analyzing}
      turnsCount={turns.length}
      hasAnyDocs={hasAnyDocs}
      aiSettings={aiSettings}
      appleIntelligenceAvailable={appleIntelligenceAvailable}
      uiLanguage={uiLanguage}
      s={s}
      onToggleTemplate={toggleTemplateSelection}
      onRunSingleTemplate={handleRunSingleTemplate}
      onRunSelectedTemplates={handleRunSelectedTemplates}
      onSelectAi={onSelectAi}
      onOpenSettings={onOpenSettings}
    />
  );

  if (!hasAnyDocs) {
    return <div className="analysis-view">{renderRunnerPanel(true)}</div>;
  }

  const copyActiveNoteMarkdown = () => {
    if (activeNote) {
      if (!navigator.clipboard?.writeText) {
        onNotify?.(s.copyFailed, true);
        return;
      }
      void navigator.clipboard
        .writeText(activeNote.markdown)
        .then(() => {
          setCopiedNote(true);
          if (noteCopiedTimerRef.current !== null) {
            window.clearTimeout(noteCopiedTimerRef.current);
          }
          noteCopiedTimerRef.current = window.setTimeout(() => setCopiedNote(false), 1_600);
          onNotify?.(s.templatesCopiedNote, false);
        })
        .catch(() => {
          onNotify?.(s.copyFailed, true);
        });
    } else {
      onCopyAnalysis();
    }
  };

  return (
    <div className="analysis-view">
      <div className="analysis-bar">
        <div
          className="analysis-doc-tabs"
          role="tablist"
          onKeyDown={(e) => handleTabListKeyDown(e)}
        >
          {notes.map((note) => (
            <button
              key={note.id}
              type="button"
              role="tab"
              aria-selected={activeNote?.id === note.id}
              className={`analysis-doc-tab${activeNote?.id === note.id ? " is-active" : ""}`}
              onClick={() => {
                setActiveDocId(note.id);
                setEditingNoteId(null);
                setShowUsedPrompt(false);
              }}
            >
              <span>{note.title}</span>
            </button>
          ))}
          {analysis !== null && (
            <button
              type="button"
              role="tab"
              aria-selected={activeDocId === "legacy"}
              className={`analysis-doc-tab${activeDocId === "legacy" ? " is-active" : ""}`}
              onClick={() => {
                setActiveDocId("legacy");
                setEditingNoteId(null);
                setShowUsedPrompt(false);
              }}
            >
              <span>{s.templatesLegacyTab}</span>
            </button>
          )}
          {aiConfigured && (
            <button
              type="button"
              className={`analysis-doc-tab analysis-doc-tab--add${runnerOpen ? " is-active" : ""}`}
              aria-expanded={runnerOpen}
              onClick={() => setRunnerOpen((v) => !v)}
            >
              <span>{s.templatesAddBtn}</span>
            </button>
          )}
        </div>

        <div className="analysis-bar__actions">
          {aiConfigured && aiSettings && onSelectAi && (
            <AiModelPicker
              ai={aiSettings}
              appleIntelligenceAvailable={appleIntelligenceAvailable}
              uiLanguage={uiLanguage}
              align="right"
              onSelectAi={onSelectAi}
              onManageProviders={() => onOpenSettings("ai")}
            />
          )}
          {aiConfigured && (
            <button
              type="button"
              className="btn btn--ghost annotator-icon-btn"
              aria-label={s.templatesRegenerateNote}
              title={s.templatesRegenerateNote}
              disabled={analyzing || turns.length === 0}
              onClick={() => {
                setEditingNoteId(null);
                if (activeNote) {
                  if (activeNote.template_id && onRunTemplates) {
                    onRunTemplates([activeNote.template_id], null, null);
                  } else if (onRunTemplates) {
                    onRunTemplates([], activeNote.prompt_used, activeNote.title);
                  }
                } else {
                  onAnalyze(analysisPreset);
                }
              }}
            >
              <IconRefresh />
            </button>
          )}
        </div>
      </div>

      {matchedRule && (
        <div className="analysis-rule-badge">
          <span className="analysis-rule-badge__dot" aria-hidden="true" />
          <span>{s.templatesProjectRuleBadge(matchedRule.name)}</span>
          {matchedRule.export_folder && (
            <code className="analysis-rule-badge__path">{matchedRule.export_folder}</code>
          )}
          <button
            type="button"
            className="btn-link"
            onClick={() => onOpenSettings("templates")}
          >
            {s.templatesManageBtn}
          </button>
        </div>
      )}

      {analyzing && (
        <div className="analysis-inline-progress" role="status">
          <span className="analysis-inline-progress__dot" aria-hidden="true" />
          <span>{analysisStage ?? s.analyzingTitle}</span>
          {onCancelAnalyze && (
            <button type="button" className="btn-link" onClick={onCancelAnalyze}>
              {s.cancelAnalyzeBtn}
            </button>
          )}
        </div>
      )}

      {runnerOpen && renderRunnerPanel()}

      {analysis !== null &&
        analysis.title.trim() !== "" &&
        analysis.title.trim() !== (recordingTitle ?? "").trim() && (
          <div className="analysis-title-suggestion">
            <span className="analysis-title-suggestion__text">{analysis.title}</span>
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              onClick={() => onApplySuggestedTitle(analysis.title)}
            >
              {s.analysisApplyTitle}
            </button>
          </div>
        )}

      <article className="analysis-sheet">
        <header className="analysis-sheet__bar">
          <div className="analysis-sheet__meta-group">
            <span className="analysis-sheet__meta">
              {activeNote ? (
                <>
                  <code>{activeNote.filename}</code> · {activeNote.model}
                </>
              ) : (
                <>
                  <code>analysis.md</code>
                  {analysis?.model ? ` · ${analysis.model}` : ""}
                </>
              )}
            </span>
            {taskStats.total > 0 && (
              <span
                className={`analysis-sheet__tasks-pill${
                  taskStats.done === taskStats.total ? " is-complete" : ""
                }`}
              >
                {s.templatesTasksProgress(taskStats.done, taskStats.total)}
              </span>
            )}
          </div>

          <div className="analysis-sheet__tools">
            {activeNote && onUpdateAiNote && (
              isEditingActive ? (
                <>
                  <span className="analysis-editor__hint">{s.templatesEditHint}</span>
                  <button
                    type="button"
                    className="btn btn--ghost btn--compact"
                    disabled={savingNote || pending === "update_ai_note"}
                    onClick={() => {
                      setEditingNoteId(null);
                      setEditDraft("");
                    }}
                  >
                    {s.templatesCancelEdit}
                  </button>
                  <button
                    type="button"
                    className="btn btn--primary btn--compact"
                    disabled={savingNote || pending === "update_ai_note" || !editDraft.trim()}
                    onClick={() => void handleSaveNoteEdit(activeNote.id)}
                  >
                    {s.templatesSaveNote}
                  </button>
                </>
              ) : (
                <button
                  type="button"
                  className="btn-link"
                  onClick={() => {
                    setEditDraft(activeNote.markdown);
                    setEditingNoteId(activeNote.id);
                  }}
                >
                  {s.templatesEditNote}
                </button>
              )
            )}
            {activeNote?.prompt_used && !isEditingActive && (
              <button
                type="button"
                className="btn-link"
                onClick={() => setShowUsedPrompt((v) => !v)}
              >
                {showUsedPrompt ? s.templatesHidePrompt : s.templatesShowPrompt}
              </button>
            )}
            {activeNote && onDeleteAiNote && !isEditingActive && (
              <ScreenshotDeleteButton
                armed={armedDeleteNoteId === activeNote.id}
                deleteLabel={s.templatesDeleteNote}
                confirmLabel={s.templatesDeleteNoteConfirm}
                onClick={() => {
                  if (armedDeleteNoteId !== activeNote.id) {
                    setArmedDeleteNoteId(activeNote.id);
                    return;
                  }
                  setArmedDeleteNoteId(null);
                  onDeleteAiNote(activeNote.id);
                }}
              />
            )}
          </div>
        </header>

        {showUsedPrompt && activeNote?.prompt_used && !isEditingActive && (
          <pre className="analysis-runner__prompt-preview">{activeNote.prompt_used}</pre>
        )}

        {docHeadings.length >= 3 && !isEditingActive && (
          <nav className="analysis-outline" aria-label={s.templatesOutlineLabel}>
            {docHeadings.map((h) => (
              <button
                key={h.id}
                type="button"
                className="analysis-outline__pill"
                onClick={() => {
                  document
                    .getElementById(h.id)
                    ?.scrollIntoView?.({ behavior: "smooth", block: "start" });
                }}
              >
                {h.text}
              </button>
            ))}
          </nav>
        )}

        <div className="analysis-sheet__body">
          {isEditingActive && activeNote ? (
            <textarea
              className="analysis-editor"
              aria-label={s.templatesEditNote}
              autoFocus
              rows={Math.min(28, Math.max(10, editDraft.split("\n").length + 2))}
              value={editDraft}
              onChange={(e) => setEditDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  e.preventDefault();
                  setEditingNoteId(null);
                  setEditDraft("");
                } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
                  e.preventDefault();
                  void handleSaveNoteEdit(activeNote.id);
                }
              }}
            />
          ) : (
            <MarkdownView
              markdown={displayMarkdown}
              sectionIdPrefix={sectionPrefix}
              onJumpTimestamp={onNoteTimestampClick}
              getTimestampPreview={getTimestampPreview}
              onToggleTask={
                activeNote && onUpdateAiNote
                  ? (lineIndex, nextChecked) => {
                      const nextMd = toggleMarkdownTaskLine(
                        activeNote.markdown,
                        lineIndex,
                        nextChecked,
                      );
                      if (nextMd !== activeNote.markdown) {
                        void onUpdateAiNote(activeNote.id, nextMd);
                      }
                    }
                  : undefined
              }
            />
          )}
        </div>

        <footer className="analysis-sheet__footer">
          <button
            type="button"
            className={`btn btn--ghost btn--compact${copiedNote ? " is-copied" : ""}`}
            disabled={pending === "copy_analysis"}
            onClick={copyActiveNoteMarkdown}
          >
            {copiedNote ? <IconCheck /> : <IconCopy />}
            <span>{copiedNote ? s.copied : s.templatesCopyMarkdown}</span>
          </button>
          {onCopyFullNote && turns.length > 0 && (
            <button
              type="button"
              className="btn btn--ghost btn--compact"
              disabled={pending === "copy_analysis"}
              onClick={() => onCopyFullNote(activeNote?.id)}
            >
              <span>{s.copyAllBtn}</span>
            </button>
          )}
          {conversationId && (
            <>
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                disabled={exportingNotes}
                title={
                  effectiveExportFolder
                    ? `${s.templatesExportBtn} → ${effectiveExportFolder}`
                    : s.templatesExportChooseBtn
                }
                onClick={() => void handleExportNotes()}
              >
                <IconExport />
                <span>{s.templatesExportBtn}</span>
              </button>
              <button
                type="button"
                className="btn btn--ghost btn--compact"
                disabled={exportingObsidian}
                onClick={async () => {
                  setExportingObsidian(true);
                  try {
                    const res = await exportObsidian(null, conversationId);
                    onNotify?.(s.obsidianExported(res.output_dir), false);
                  } catch (err) {
                    onNotify?.(err instanceof Error ? err.message : String(err), true);
                  } finally {
                    setExportingObsidian(false);
                  }
                }}
              >
                <IconExport />
                <span>{s.exportObsidian}</span>
              </button>
            </>
          )}
        </footer>
      </article>
    </div>
  );
}
