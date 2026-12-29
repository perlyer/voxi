import type { Dispatch, SetStateAction } from "react";

import type { UiStrings } from "../../i18n";
import { IconRedo, IconTrash, IconUndo } from "../icons";
import { PALETTE, type AnnotatorTool } from "./geometry";

export interface AnnotatorToolbarProps {
  tools: ReadonlyArray<{ id: AnnotatorTool; label: string }>;
  tool: AnnotatorTool;
  setTool: Dispatch<SetStateAction<AnnotatorTool>>;
  color: string;
  setColor: Dispatch<SetStateAction<string>>;
  canUndo: boolean;
  canRedo: boolean;
  hasSelection: boolean;
  s: Pick<UiStrings["transcript"], "annotatorMarkupToggle" | "annotatorUndo" | "annotatorRedo" | "annotatorDelete">;
  onUndo: () => void;
  onRedo: () => void;
  onDeleteSelected: () => void;
}

export function AnnotatorToolbar({
  tools,
  tool,
  setTool,
  color,
  setColor,
  canUndo,
  canRedo,
  hasSelection,
  s,
  onUndo,
  onRedo,
  onDeleteSelected,
}: AnnotatorToolbarProps) {
  return (
          <div
            className="annotator-markup-bar"
            role="toolbar"
            aria-label={s.annotatorMarkupToggle}
            onPointerDown={(e) => e.stopPropagation()}
            onDoubleClick={(e) => e.stopPropagation()}
          >
            <div className="annotator-tools">
              {tools.map((t) => (
                <span key={t.id} style={{ display: "contents" }}>
                  {t.id === "redact_pixel" && <span className="annotator-sep" aria-hidden="true" />}
                  <button
                    type="button"
                    className={`annotator-tool-btn${tool === t.id ? " is-active" : ""}`}
                    onClick={() => setTool(t.id)}
                  >
                    <span>{t.label}</span>
                  </button>
                </span>
              ))}
            </div>
            <span className="annotator-sep" aria-hidden="true" />
            <div className="annotator-colors">
              {PALETTE.map((hex) => (
                <button
                  key={hex}
                  type="button"
                  className={`annotator-swatch${color === hex ? " is-active" : ""}`}
                  style={{ background: hex }}
                  aria-label={hex}
                  onClick={() => setColor(hex)}
                />
              ))}
            </div>
            <span className="annotator-sep" aria-hidden="true" />
            <div className="annotator-history">
              <button
                type="button"
                className="annotator-tool-icon-btn"
                aria-label={s.annotatorUndo}
                title={s.annotatorUndo}
                disabled={!canUndo}
                onClick={onUndo}
              >
                <IconUndo />
              </button>
              <button
                type="button"
                className="annotator-tool-icon-btn"
                aria-label={s.annotatorRedo}
                title={s.annotatorRedo}
                disabled={!canRedo}
                onClick={onRedo}
              >
                <IconRedo />
              </button>
              {hasSelection && (
                <button
                  type="button"
                  className="annotator-tool-icon-btn"
                  onClick={onDeleteSelected}
                  aria-label={s.annotatorDelete}
                  title={s.annotatorDelete}
                >
                  <IconTrash />
                </button>
              )}
            </div>
          </div>
  );
}
