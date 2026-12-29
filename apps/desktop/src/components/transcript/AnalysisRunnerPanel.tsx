import { useState } from "react";

import type { UiStrings } from "../../i18n";
import type { AiSettings, AiTemplate, AnalysisNoteV1 } from "../../model";
import { AiModelPicker } from "../AiModelPicker";
import { IconPlay, IconSparkles } from "../icons";

export interface AnalysisRunnerPanelProps {
  standalone?: boolean;
  resolvedTemplates: readonly AiTemplate[];
  notes: readonly AnalysisNoteV1[];
  selectedTemplateIds: readonly string[];
  customTitle: string;
  setCustomTitle: (value: string) => void;
  customPrompt: string;
  setCustomPrompt: (value: string) => void;
  analyzing: boolean;
  turnsCount: number;
  hasAnyDocs: boolean;
  aiSettings?: AiSettings;
  appleIntelligenceAvailable: boolean;
  uiLanguage?: string;
  s: UiStrings["transcript"];
  onToggleTemplate: (id: string) => void;
  onRunSingleTemplate: (templateId: string) => void;
  onRunSelectedTemplates: () => void;
  onSelectAi?: (nextAi: AiSettings) => void;
  onOpenSettings: (category?: "speech" | "screen" | "ai" | "templates") => void;
}

export function AnalysisRunnerPanel({
  standalone = false,
  resolvedTemplates,
  notes,
  selectedTemplateIds,
  customTitle,
  setCustomTitle,
  customPrompt,
  setCustomPrompt,
  analyzing,
  turnsCount,
  hasAnyDocs,
  aiSettings,
  appleIntelligenceAvailable,
  uiLanguage,
  s,
  onToggleTemplate,
  onRunSingleTemplate,
  onRunSelectedTemplates,
  onSelectAi,
  onOpenSettings,
}: AnalysisRunnerPanelProps) {
  const [expandedPromptId, setExpandedPromptId] = useState<string | null>(null);
  const generatedTemplateIds = new Set(
    notes.map((n) => n.template_id).filter((id): id is string => Boolean(id)),
  );
  const totalSelectedCount =
    selectedTemplateIds.length + (customPrompt.trim() ? 1 : 0);

  return (
    <div
      className={`analysis-runner${standalone ? " analysis-runner--standalone" : ""}`}
    >
      <p className="analysis-runner__hint">{s.templatesQuickHint}</p>
      <div className="analysis-runner__list">
        {resolvedTemplates.map((tpl) => {
          const checked = selectedTemplateIds.includes(tpl.id);
          const expanded = expandedPromptId === tpl.id;
          const alreadyDone = generatedTemplateIds.has(tpl.id);
          return (
            <div
              key={tpl.id}
              className={`analysis-runner__item${checked ? " is-checked" : ""}`}
            >
              <div className="analysis-runner__row">
                <label className="analysis-runner__check">
                  <input
                    type="checkbox"
                    checked={checked}
                    onChange={() => onToggleTemplate(tpl.id)}
                  />
                  <span className="analysis-runner__name">{tpl.name}</span>
                  <code className="analysis-runner__file">{tpl.filename}</code>
                  {alreadyDone && (
                    <span className="analysis-runner__done" aria-hidden="true">
                      ✓
                    </span>
                  )}
                </label>
                <div className="analysis-runner__row-actions">
                  <button
                    type="button"
                    className="btn-link analysis-runner__peek"
                    onClick={() => setExpandedPromptId(expanded ? null : tpl.id)}
                  >
                    {expanded ? s.templatesHidePrompt : s.templatesShowPrompt}
                  </button>
                  <button
                    type="button"
                    className="analysis-runner__quick-play"
                    aria-label={tpl.name}
                    title={tpl.name}
                    disabled={analyzing || turnsCount === 0}
                    onClick={() => onRunSingleTemplate(tpl.id)}
                  >
                    <IconPlay />
                  </button>
                </div>
              </div>
              {expanded && (
                <pre className="analysis-runner__prompt-preview">{tpl.prompt}</pre>
              )}
            </div>
          );
        })}
      </div>

      <div className="analysis-runner__custom">
        <input
          type="text"
          className="analysis-runner__custom-title"
          aria-label={s.templatesCustomTitlePlaceholder}
          placeholder={s.templatesCustomTitlePlaceholder}
          value={customTitle}
          onChange={(e) => setCustomTitle(e.target.value)}
        />
        <textarea
          className="analysis-runner__custom-prompt"
          rows={2}
          aria-label={s.templatesCustomPlaceholder}
          placeholder={s.templatesCustomQuickPlaceholder}
          value={customPrompt}
          onChange={(e) => setCustomPrompt(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && (e.metaKey || e.ctrlKey) && customPrompt.trim()) {
              e.preventDefault();
              onRunSelectedTemplates();
            }
          }}
        />
      </div>

      <div className="analysis-runner__foot">
        <div className="analysis-runner__left">
          {aiSettings && onSelectAi && !hasAnyDocs && (
            <AiModelPicker
              ai={aiSettings}
              appleIntelligenceAvailable={appleIntelligenceAvailable}
              uiLanguage={uiLanguage}
              onSelectAi={onSelectAi}
              onManageProviders={() => onOpenSettings("ai")}
            />
          )}
          <button
            type="button"
            className="btn-link"
            onClick={() => onOpenSettings("templates")}
          >
            {s.templatesManageBtn}
          </button>
        </div>
        <button
          type="button"
          className="btn btn--primary btn--compact"
          disabled={analyzing || turnsCount === 0 || totalSelectedCount === 0}
          onClick={onRunSelectedTemplates}
        >
          <IconSparkles />
          <span>{s.templatesRunBtn(totalSelectedCount)}</span>
        </button>
      </div>
    </div>
  );
}
