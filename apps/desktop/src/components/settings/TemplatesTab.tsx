import {
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
} from "react";

import { pickExportFolder, pickTemplateMarkdown } from "../../api";
import { handleTabListKeyDown } from "../../hooks/useTabListKeys";
import type { UiStrings } from "../../i18n";
import {
  defaultAiTemplatesForLang,
  type AiProjectRule,
  type AiSettings,
  type AiTemplate,
  type AppSettings,
} from "../../model";
import { IconRefresh, IconTrash, IconUpload } from "../icons";
import { parseKeywords } from "./types";

export interface TemplatesTabProps {
  draft: AppSettings;
  setDraft: Dispatch<SetStateAction<AppSettings>>;
  updateAi: (patch: Partial<AiSettings>) => void;
  selectedTemplateId: string;
  setSelectedTemplateId: Dispatch<SetStateAction<string>>;
  selectedRuleId: string | null;
  setSelectedRuleId: Dispatch<SetStateAction<string | null>>;
  ruleKeywordsText: Record<string, string>;
  setRuleKeywordsText: Dispatch<SetStateAction<Record<string, string>>>;
  mountedRef: MutableRefObject<boolean>;
  s: UiStrings["settings"];
}

export function TemplatesTab({
  draft,
  setDraft,
  updateAi,
  selectedTemplateId,
  setSelectedTemplateId,
  selectedRuleId,
  setSelectedRuleId,
  ruleKeywordsText,
  setRuleKeywordsText,
  mountedRef,
  s,
}: TemplatesTabProps) {
  const [armedAction, setArmedAction] = useState<
    "reset" | "delete_tpl" | "delete_rule" | null
  >(null);
  const armTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (armTimerRef.current !== null) {
        window.clearTimeout(armTimerRef.current);
      }
    };
  }, []);

  const arm = (action: "reset" | "delete_tpl" | "delete_rule") => {
    setArmedAction(action);
    if (armTimerRef.current !== null) {
      window.clearTimeout(armTimerRef.current);
    }
    armTimerRef.current = window.setTimeout(() => {
      armTimerRef.current = null;
      if (mountedRef.current) setArmedAction(null);
    }, 3_000);
  };

              const templates: AiTemplate[] =
                draft.ai.templates && draft.ai.templates.length > 0
                  ? draft.ai.templates
                  : defaultAiTemplatesForLang(draft.ui_language).map((t) => ({
                      ...t,
                    }));
              const activeTpl =
                templates.find((t) => t.id === selectedTemplateId) ??
                templates[0];
              const updateTemplates = (next: AiTemplate[]) =>
                updateAi({ templates: next });
              const patchActiveTpl = (patch: Partial<AiTemplate>) => {
                if (!activeTpl) return;
                updateTemplates(
                  templates.map((t) =>
                    t.id === activeTpl.id ? { ...t, ...patch } : t,
                  ),
                );
              };

              const projectRules: AiProjectRule[] = draft.ai.project_rules ?? [];
              const activeRule =
                projectRules.find((r) => r.id === selectedRuleId) ??
                projectRules[0] ??
                null;
              const updateRules = (next: AiProjectRule[]) =>
                updateAi({ project_rules: next });
              const patchActiveRule = (patch: Partial<AiProjectRule>) => {
                if (!activeRule) return;
                updateRules(
                  projectRules.map((r) =>
                    r.id === activeRule.id ? { ...r, ...patch } : r,
                  ),
                );
              };

              return (
                <>
                  <section className="settings-card">
                    <div className="settings-card__head">
                      <h3>{s.aiTemplatesHeading}</h3>
                      <div className="template-toolbar">
                        <button
                          type="button"
                          className="template-icon-btn template-icon-btn--accent"
                          aria-label={s.aiTemplatesAddBtn}
                          data-tooltip={s.aiTemplatesAddBtn}
                          onClick={() => {
                            const id = `tpl_${Date.now().toString(36)}`;
                            const created: AiTemplate = {
                              id,
                              name:
                                draft.ui_language === "en"
                                  ? "New Template"
                                  : "Новый шаблон",
                              filename: "custom.md",
                              prompt: "",
                              run_by_default: false,
                            };
                            updateTemplates([...templates, created]);
                            setSelectedTemplateId(id);
                          }}
                        >
                          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
                            <path
                              d="M7 2.5 V11.5 M2.5 7 H11.5"
                              fill="none"
                              stroke="currentColor"
                              strokeWidth="1.8"
                              strokeLinecap="round"
                            />
                          </svg>
                        </button>
                        <button
                          type="button"
                          className="template-icon-btn"
                          aria-label={s.aiTemplatesImportBtn}
                          data-tooltip={s.aiTemplatesImportBtn}
                          onClick={() => {
                            void pickTemplateMarkdown()
                              .then((file) => {
                                if (!mountedRef.current || !file) return;
                                const id = `tpl_${Date.now().toString(36)}`;
                                const created: AiTemplate = {
                                  id,
                                  name: file.name,
                                  filename: file.filename,
                                  prompt:
                                    draft.ui_language === "en"
                                      ? `Produce a Markdown document following this exact structure and style:\n\n${file.content}`
                                      : `Сформируй Markdown-документ строго по этой структуре и стилю:\n\n${file.content}`,
                                  run_by_default: false,
                                };
                                setDraft((prev) => {
                                  const cur =
                                    prev.ai.templates && prev.ai.templates.length > 0
                                      ? prev.ai.templates
                                      : defaultAiTemplatesForLang(prev.ui_language).map((t) => ({
                                          ...t,
                                        }));
                                  return {
                                    ...prev,
                                    ai: {
                                      ...prev.ai,
                                      templates: [...cur, created],
                                    },
                                  };
                                });
                                setSelectedTemplateId(id);
                              })
                              .catch(() => {});
                          }}
                        >
                          <IconUpload />
                        </button>
                        <button
                          type="button"
                          className={`template-icon-btn${
                            armedAction === "reset" ? " btn--danger-inline" : ""
                          }`}
                          aria-label={
                            armedAction === "reset"
                              ? s.confirmDeleteAction
                              : s.aiTemplatesResetBtn
                          }
                          data-tooltip={
                            armedAction === "reset"
                              ? s.confirmDeleteAction
                              : s.aiTemplatesResetBtn
                          }
                          onClick={() => {
                            if (armedAction !== "reset") {
                              arm("reset");
                              return;
                            }
                            setArmedAction(null);
                            const fresh = defaultAiTemplatesForLang(
                              draft.ui_language,
                            );
                            updateTemplates(fresh);
                            setSelectedTemplateId(fresh[0].id);
                          }}
                        >
                          <IconRefresh />
                        </button>
                        {activeTpl && templates.length > 1 && (
                          <button
                            type="button"
                            className={`template-icon-btn template-icon-btn--danger${
                              armedAction === "delete_tpl"
                                ? " btn--danger-inline"
                                : ""
                            }`}
                            aria-label={
                              armedAction === "delete_tpl"
                                ? s.confirmDeleteAction
                                : s.aiTemplatesDeleteBtn
                            }
                            data-tooltip={
                              armedAction === "delete_tpl"
                                ? s.confirmDeleteAction
                                : s.aiTemplatesDeleteBtn
                            }
                            onClick={() => {
                              if (armedAction !== "delete_tpl") {
                                arm("delete_tpl");
                                return;
                              }
                              setArmedAction(null);
                              const remaining = templates.filter(
                                (t) => t.id !== activeTpl.id,
                              );
                              updateTemplates(remaining);
                              setSelectedTemplateId(remaining[0]?.id ?? "");
                            }}
                          >
                            <IconTrash />
                          </button>
                        )}
                      </div>
                    </div>
                    <p className="settings-note">{s.aiTemplatesDesc}</p>

                    <div
                      className="template-pill-list"
                      role="tablist"
                      aria-label={s.aiTemplatesHeading}
                      onKeyDown={(e) => handleTabListKeyDown(e)}
                    >
                      {templates.map((tpl) => (
                        <button
                          key={tpl.id}
                          type="button"
                          role="tab"
                          aria-selected={activeTpl?.id === tpl.id}
                          className={`btn btn--compact ${
                            activeTpl?.id === tpl.id ? "btn--primary" : "btn--ghost"
                          }`}
                          onClick={() => setSelectedTemplateId(tpl.id)}
                        >
                          <span>{tpl.name || tpl.filename}</span>
                          {tpl.run_by_default && (
                            <span
                              className="template-pill-dot"
                              aria-hidden="true"
                            />
                          )}
                        </button>
                      ))}
                    </div>

                    {activeTpl && (
                      <div className="template-editor">
                        <div className="settings-grid-2">
                          <label className="settings-field">
                            <span>{s.aiTemplateNameLabel}</span>
                            <input
                              type="text"
                              value={activeTpl.name}
                              onChange={(e) =>
                                patchActiveTpl({ name: e.target.value })
                              }
                            />
                          </label>
                          <label className="settings-field">
                            <span>{s.aiTemplateFilenameLabel}</span>
                            <input
                              type="text"
                              value={activeTpl.filename}
                              placeholder="summary.md"
                              onChange={(e) =>
                                patchActiveTpl({ filename: e.target.value })
                              }
                            />
                          </label>
                        </div>

                        <label className="settings-field">
                          <span>{s.aiTemplatePromptLabel}</span>
                          <textarea
                            className="template-prompt-textarea"
                            rows={7}
                            placeholder={s.aiTemplatePromptPlaceholder}
                            value={activeTpl.prompt}
                            onChange={(e) =>
                              patchActiveTpl({ prompt: e.target.value })
                            }
                          />
                        </label>

                        <label className="settings-toggle">
                          <span>
                            <strong>{s.aiTemplateDefaultLabel}</strong>
                            <small>{s.aiTemplateDefaultHint}</small>
                          </span>
                          <input
                            type="checkbox"
                            className="settings-switch"
                            checked={activeTpl.run_by_default}
                            onChange={(e) =>
                              patchActiveTpl({
                                run_by_default: e.target.checked,
                              })
                            }
                          />
                        </label>
                      </div>
                    )}
                  </section>

                  <section className="settings-card">
                    <div className="settings-card__head">
                      <h3>{s.aiRulesHeading}</h3>
                      <div className="template-toolbar">
                        <button
                          type="button"
                          className="template-icon-btn template-icon-btn--accent"
                          aria-label={s.aiRulesAddBtn}
                          data-tooltip={s.aiRulesAddBtn}
                          onClick={() => {
                            const id = `rule_${Date.now().toString(36)}`;
                            const defaultTplIds = templates
                              .filter((t) => t.run_by_default)
                              .map((t) => t.id);
                            const created: AiProjectRule = {
                              id,
                              name:
                                draft.ui_language === "en"
                                  ? "New Project"
                                  : "Новый проект",
                              enabled: true,
                              match_keywords: [],
                              template_ids:
                                defaultTplIds.length > 0
                                  ? defaultTplIds
                                  : templates.slice(0, 1).map((t) => t.id),
                              export_folder: null,
                              auto_export: true,
                            };
                            updateRules([...projectRules, created]);
                            setRuleKeywordsText((prev) => ({
                              ...prev,
                              [id]: "",
                            }));
                            setSelectedRuleId(id);
                          }}
                        >
                          <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
                            <path
                              d="M7 2.5 V11.5 M2.5 7 H11.5"
                              fill="none"
                              stroke="currentColor"
                              strokeWidth="1.8"
                              strokeLinecap="round"
                            />
                          </svg>
                        </button>
                        {activeRule && (
                          <button
                            type="button"
                            className={`template-icon-btn template-icon-btn--danger${
                              armedAction === "delete_rule"
                                ? " btn--danger-inline"
                                : ""
                            }`}
                            aria-label={
                              armedAction === "delete_rule"
                                ? s.confirmDeleteAction
                                : s.aiRuleDeleteBtn
                            }
                            data-tooltip={
                              armedAction === "delete_rule"
                                ? s.confirmDeleteAction
                                : s.aiRuleDeleteBtn
                            }
                            onClick={() => {
                              if (armedAction !== "delete_rule") {
                                arm("delete_rule");
                                return;
                              }
                              setArmedAction(null);
                              const remaining = projectRules.filter(
                                (r) => r.id !== activeRule.id,
                              );
                              updateRules(remaining);
                              setSelectedRuleId(remaining[0]?.id ?? null);
                            }}
                          >
                            <IconTrash />
                          </button>
                        )}
                      </div>
                    </div>
                    <p className="settings-note">{s.aiRulesDesc}</p>

                    {projectRules.length === 0 ? (
                      <p className="settings-note">{s.aiRulesEmpty}</p>
                    ) : (
                      <>
                        <div className="template-pill-list">
                          {projectRules.map((rule) => (
                            <button
                              key={rule.id}
                              type="button"
                              className={`btn btn--compact ${
                                activeRule?.id === rule.id
                                  ? "btn--primary"
                                  : "btn--ghost"
                              }`}
                              onClick={() => setSelectedRuleId(rule.id)}
                            >
                              <span>{rule.name || rule.id}</span>
                              {rule.enabled && (
                                <span
                                  className="template-pill-dot"
                                  aria-hidden="true"
                                />
                              )}
                            </button>
                          ))}
                        </div>

                        {activeRule && (
                          <div className="template-editor project-rule-card">
                            <div className="settings-grid-2">
                              <label className="settings-field">
                                <span>{s.aiRuleNameLabel}</span>
                                <input
                                  type="text"
                                  placeholder={s.aiRuleNamePlaceholder}
                                  value={activeRule.name}
                                  onChange={(e) =>
                                    patchActiveRule({ name: e.target.value })
                                  }
                                />
                              </label>
                              <label className="settings-field">
                                <span>{s.aiRuleKeywordsLabel}</span>
                                <input
                                  type="text"
                                  placeholder={s.aiRuleKeywordsPlaceholder}
                                  value={
                                    ruleKeywordsText[activeRule.id] ??
                                    activeRule.match_keywords.join(", ")
                                  }
                                  onChange={(e) => {
                                    const raw = e.target.value;
                                    setRuleKeywordsText((prev) => ({
                                      ...prev,
                                      [activeRule.id]: raw,
                                    }));
                                  }}
                                  onBlur={(e) => {
                                    const parsed = parseKeywords(e.target.value);
                                    setRuleKeywordsText((prev) => ({
                                      ...prev,
                                      [activeRule.id]: parsed.join(", "),
                                    }));
                                    patchActiveRule({
                                      match_keywords: parsed,
                                    });
                                  }}
                                />
                              </label>
                            </div>

                            <label className="settings-toggle">
                              <span>
                                <strong>{s.aiRuleEnabledLabel}</strong>
                              </span>
                              <input
                                type="checkbox"
                                className="settings-switch"
                                checked={activeRule.enabled}
                                onChange={(e) =>
                                  patchActiveRule({
                                    enabled: e.target.checked,
                                  })
                                }
                              />
                            </label>

                            <div className="settings-field">
                              <span>{s.aiRuleTemplatesLabel}</span>
                              <div className="project-rule-templates">
                                {templates.map((tpl) => {
                                  const checked = activeRule.template_ids.includes(
                                    tpl.id,
                                  );
                                  return (
                                    <label
                                      key={tpl.id}
                                      className={`project-rule-tpl-chip${
                                        checked ? " is-selected" : ""
                                      }`}
                                    >
                                      <input
                                        type="checkbox"
                                        checked={checked}
                                        onChange={(e) => {
                                          const nextIds = e.target.checked
                                            ? [...activeRule.template_ids, tpl.id]
                                            : activeRule.template_ids.filter(
                                                (id) => id !== tpl.id,
                                              );
                                          patchActiveRule({
                                            template_ids: nextIds,
                                          });
                                        }}
                                      />
                                      <span>{tpl.name}</span>
                                    </label>
                                  );
                                })}
                              </div>
                            </div>

                            <div className="settings-field">
                              <span>{s.aiRuleFolderLabel}</span>
                              <div className="settings-row">
                                <code className="export-folder-path">
                                  {activeRule.export_folder ||
                                    s.aiRuleFolderEmpty}
                                </code>
                                <button
                                  type="button"
                                  className="btn btn--ghost btn--compact"
                                  onClick={() => {
                                    const targetRuleId = activeRule.id;
                                    void pickExportFolder()
                                      .then((folder) => {
                                        if (!folder || !mountedRef.current) return;
                                        setDraft((prev) => ({
                                          ...prev,
                                          ai: {
                                            ...prev.ai,
                                            project_rules: (
                                              prev.ai.project_rules ?? []
                                            ).map((r) =>
                                              r.id === targetRuleId
                                                ? { ...r, export_folder: folder }
                                                : r,
                                            ),
                                          },
                                        }));
                                      })
                                      .catch(() => {});
                                  }}
                                >
                                  <span>{s.aiExportChooseBtn}</span>
                                </button>
                                {activeRule.export_folder && (
                                  <button
                                    type="button"
                                    className="btn btn--ghost btn--compact"
                                    onClick={() =>
                                      patchActiveRule({ export_folder: null })
                                    }
                                  >
                                    <span>{s.aiExportClearBtn}</span>
                                  </button>
                                )}
                              </div>
                            </div>

                            <label className="settings-toggle">
                              <span>
                                <strong>{s.aiRuleAutoExportLabel}</strong>
                                <small>{s.aiRuleAutoExportHint}</small>
                              </span>
                              <input
                                type="checkbox"
                                className="settings-switch"
                                checked={activeRule.auto_export}
                                onChange={(e) =>
                                  patchActiveRule({
                                    auto_export: e.target.checked,
                                  })
                                }
                              />
                            </label>
                          </div>
                        )}
                      </>
                    )}
                  </section>

                  <section className="settings-card">
                    <h3>{s.aiExportHeading}</h3>
                    <div className="settings-field">
                      <span>{s.aiExportFolderLabel}</span>
                      <div className="settings-row">
                        <code className="export-folder-path">
                          {draft.ai.export_folder || s.aiExportFolderEmpty}
                        </code>
                        <button
                          type="button"
                          className="btn btn--ghost btn--compact"
                          onClick={() => {
                            void pickExportFolder()
                              .then((folder) => {
                                if (!folder || !mountedRef.current) return;
                                setDraft((prev) => ({
                                  ...prev,
                                  ai: {
                                    ...prev.ai,
                                    export_folder: folder,
                                  },
                                }));
                              })
                              .catch(() => {});
                          }}
                        >
                          <span>{s.aiExportChooseBtn}</span>
                        </button>
                        {draft.ai.export_folder && (
                          <button
                            type="button"
                            className="btn btn--ghost btn--compact"
                            onClick={() =>
                              updateAi({
                                export_folder: null,
                                auto_export_notes: false,
                              })
                            }
                          >
                            <span>{s.aiExportClearBtn}</span>
                          </button>
                        )}
                      </div>
                    </div>
                    <label className="settings-toggle">
                      <span>
                        <strong>{s.aiAutoExportLabel}</strong>
                        <small>{s.aiAutoExportHint}</small>
                      </span>
                      <input
                        type="checkbox"
                        className="settings-switch"
                        disabled={!draft.ai.export_folder}
                        checked={Boolean(
                          draft.ai.auto_export_notes &&
                            draft.ai.export_folder,
                        )}
                        onChange={(e) =>
                          updateAi({ auto_export_notes: e.target.checked })
                        }
                      />
                    </label>
                  </section>
                </>
              );
}
