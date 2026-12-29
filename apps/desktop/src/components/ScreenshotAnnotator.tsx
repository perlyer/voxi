import { AnnotationSvgLayer } from "./annotator/AnnotationSvgLayer";
import {
  AnnotatorFooter,
  AnnotatorZoomControls,
  appendScreenshotQueryParam,
} from "./annotator/AnnotatorFooter";
import { AnnotatorHeader } from "./annotator/AnnotatorHeader";
import { AnnotatorToolbar } from "./annotator/AnnotatorToolbar";
import {
  drawRedactionsPreviewToCanvas,
  MIN_ZOOM,
  PALETTE,
  type AnnotatorTool,
  type SourceCanvasCache,
} from "./annotator/geometry";
import { useAnnotatorDrawing } from "./annotator/useAnnotatorDrawing";
import { useZoomPan } from "./annotator/useZoomPan";
export type { AnnotatorTool } from "./annotator/geometry";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";

import { getStrings } from "../i18n";
import {
  screenshotImageUrl,
  type AnnotationItem,
  type AnnotationsV1,
  type ScreenshotEntry,
  type ScreenshotStatus,
} from "../model";
import { IconChevronLeft, IconChevronRight } from "./icons";
import { useDialogFocusTrap } from "./settingsShared";

export interface ScreenshotAnnotatorProps {
  conversationId: string;
  screenshot: ScreenshotEntry;
  screenshots?: readonly ScreenshotEntry[];
  audioBaseUrl: string | null;
  uiLanguage?: string;
  quickMode?: boolean;
  aiEnabled?: boolean;
  onSave: (annotations: AnnotationsV1, caption: string | null) => Promise<boolean | void> | void;
  onClose: () => void;
  onSelectScreenshot?: (screenshotId: string) => void;
  onJumpToAudio?: (ms: number) => void;
  onCopyImage?: (screenshotId: string) => void;
  onSetStatus?: (screenshotId: string, status: ScreenshotStatus) => void;
  onDelete?: (screenshotId: string) => void;
  onDescribeAi?: (screenshotId: string) => Promise<void>;
}

export function ScreenshotAnnotator({
  conversationId,
  screenshot,
  screenshots,
  audioBaseUrl,
  uiLanguage,
  quickMode = false,
  aiEnabled = false,
  onSave,
  onClose,
  onSelectScreenshot,
  onJumpToAudio,
  onCopyImage,
  onSetStatus,
  onDelete,
  onDescribeAi,
}: ScreenshotAnnotatorProps) {
  const s = getStrings(uiLanguage).transcript;
  const arrowMarkerId = useId();
  const [markupOpen, setMarkupOpen] = useState<boolean>(quickMode);
  const [tool, setTool] = useState<AnnotatorTool>(() => (quickMode ? "arrow" : "select"));
  const activeTool: AnnotatorTool = markupOpen ? tool : "select";
  const [color, setColor] = useState<string>(PALETTE[0]);
  const [editorState, setEditorState] = useState<{
    items: AnnotationItem[];
    past: AnnotationItem[][];
    future: AnnotationItem[][];
  }>(() => ({
    items: screenshot.annotations?.items ?? [],
    past: [],
    future: [],
  }));
  const items = editorState.items;
  const history = editorState.past;
  const redoStack = editorState.future;
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [caption, setCaption] = useState<string>(screenshot.caption ?? "");
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState(false);
  const [confirmDiscard, setConfirmDiscard] = useState(false);
  const [describing, setDescribing] = useState(false);
  const [armedDelete, setArmedDelete] = useState(false);
  const [spacePressed, setSpacePressed] = useState(false);

  const dialogRef = useRef<HTMLDivElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);

  useDialogFocusTrap(dialogRef, !quickMode);
  const imgRef = useRef<HTMLImageElement>(null);
  const pixelCanvasRef = useRef<HTMLCanvasElement>(null);
  const activeThumbRef = useRef<HTMLButtonElement>(null);
  const sourceCanvasCacheRef = useRef<SourceCanvasCache | null>(null);
  const switchingRef = useRef(false);
  const itemsRef = useRef(items);
  itemsRef.current = items;
  const imgW = Math.max(1, screenshot.width);
  const imgH = Math.max(1, screenshot.height);
  const {
    zoom,
    pan,
    zoomRef,
    isPanning,
    stageW,
    stageH,
    applyZoom,
    resetZoomPan,
    handleBodyPointerDown,
    handleBodyPointerMove,
    handleBodyPointerUp,
    handleBodyDoubleClick,
  } = useZoomPan({ bodyRef, stageRef, imgW, imgH, activeTool, spacePressed });
  const isDirtyRef = useRef(false);
  const lastServerCaptionRef = useRef<string>(screenshot.caption ?? "");
  const awaitingAiCaptionRef = useRef(false);

  const navList =
    !quickMode && screenshots && screenshots.length > 1 && onSelectScreenshot
      ? screenshots
      : null;
  const currentIndex = navList
    ? navList.findIndex((entry) => entry.id === screenshot.id)
    : -1;

  useEffect(() => {
    setArmedDelete(false);
  }, [screenshot.id]);

  useEffect(() => {
    if (!armedDelete) return;
    const timer = window.setTimeout(() => setArmedDelete(false), 3200);
    return () => window.clearTimeout(timer);
  }, [armedDelete]);
  const hasPrev = Boolean(navList && currentIndex > 0);
  const hasNext = Boolean(navList && currentIndex >= 0 && currentIndex < navList.length - 1);

  const imgUrl = appendScreenshotQueryParam(
    screenshotImageUrl(
      audioBaseUrl,
      conversationId,
      screenshot.relative_path,
    ),
    "raw",
    "1",
  );

  // Full editor reset ONLY when switching to a different screenshot ID.
  // Background voxi://state pushes for the same screenshot ID must not wipe unsaved markup.
  useEffect(() => {
    setEditorState({
      items: screenshot.annotations?.items ?? [],
      past: [],
      future: [],
    });
    setCaption(screenshot.caption ?? "");
    setSelectedId(null);
    resetDrawingRef.current();
    setSaveError(false);
    setConfirmDiscard(false);
    resetZoomPan();
    isDirtyRef.current = false;
    lastServerCaptionRef.current = screenshot.caption ?? "";
    awaitingAiCaptionRef.current = false;
    activeThumbRef.current?.scrollIntoView?.({
      behavior: "smooth",
      inline: "center",
      block: "nearest",
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [screenshot.id]);

  // Sync caption updates from backend (e.g. "Describe with AI") without touching drawings.
  useEffect(() => {
    const incoming = screenshot.caption ?? "";
    if (incoming === lastServerCaptionRef.current) return;
    lastServerCaptionRef.current = incoming;
    if (!isDirtyRef.current || awaitingAiCaptionRef.current) {
      setCaption(incoming);
      awaitingAiCaptionRef.current = false;
    }
  }, [screenshot.caption]);

  const commitNewItems = useCallback((next: AnnotationItem[]) => {
    isDirtyRef.current = true;
    setSaveError(false);
    setEditorState((prev) => ({
      items: next,
      past: [...prev.past.slice(-30), prev.items],
      future: [],
    }));
  }, []);

  const handleUndo = useCallback(() => {
    setEditorState((prev) => {
      if (prev.past.length === 0) return prev;
      const last = prev.past[prev.past.length - 1];
      isDirtyRef.current = true;
      return {
        items: last,
        past: prev.past.slice(0, -1),
        future: [...prev.future, prev.items],
      };
    });
    setSelectedId(null);
  }, []);

  const handleRedo = useCallback(() => {
    setEditorState((prev) => {
      if (prev.future.length === 0) return prev;
      const next = prev.future[prev.future.length - 1];
      isDirtyRef.current = true;
      return {
        items: next,
        past: [...prev.past, prev.items],
        future: prev.future.slice(0, -1),
      };
    });
    setSelectedId(null);
  }, []);

  const handleRequestClose = useCallback(() => {
    if (!quickMode && isDirtyRef.current && !confirmDiscard) {
      setConfirmDiscard(true);
      return;
    }
    setConfirmDiscard(false);
    onClose();
  }, [confirmDiscard, onClose, quickMode]);

  const handleDeleteSelected = useCallback(() => {
    if (!selectedId) return;
    commitNewItems(itemsRef.current.filter((item) => item.id !== selectedId));
    setSelectedId(null);
  }, [selectedId, commitNewItems]);

  const drawRedactionsPreview = useCallback(() => {
    drawRedactionsPreviewToCanvas(
      pixelCanvasRef.current,
      imgRef.current,
      items,
      draftItemRefForDraw.current,
      imgUrl ?? null,
      sourceCanvasCacheRef,
    );
  }, [items, imgUrl]);

  useEffect(() => {
    drawRedactionsPreview();
  }, [drawRedactionsPreview]);

  const saveAndOptionallyClose = useCallback(
    async (closeAfter: boolean) => {
      setSaving(true);
      setSaveError(false);
      try {
        const res = await onSave(
          { schema_version: 1, items: itemsRef.current },
          caption.trim() || null,
        );
        if (res === false) {
          setSaveError(true);
          return;
        }
        isDirtyRef.current = false;
        setConfirmDiscard(false);
        if (closeAfter) {
          onClose();
        }
      } catch {
        setSaveError(true);
      } finally {
        setSaving(false);
      }
    },
    [caption, onClose, onSave],
  );

  const ensureSavedBeforeAction = useCallback(async (): Promise<boolean> => {
    if (!isDirtyRef.current) return true;
    setSaving(true);
    setSaveError(false);
    try {
      const res = await onSave(
        { schema_version: 1, items: itemsRef.current },
        caption.trim() || null,
      );
      if (res === false) {
        setSaveError(true);
        return false;
      }
      isDirtyRef.current = false;
      return true;
    } catch {
      setSaveError(true);
      return false;
    } finally {
      setSaving(false);
    }
  }, [caption, onSave]);

  const navigateToScreenshot = useCallback(
    async (targetId: string) => {
      if (!onSelectScreenshot || targetId === screenshot.id || switchingRef.current) {
        return;
      }
      switchingRef.current = true;
      try {
        const saved = await ensureSavedBeforeAction();
        if (!saved) return;
        onSelectScreenshot(targetId);
      } finally {
        switchingRef.current = false;
      }
    },
    [ensureSavedBeforeAction, onSelectScreenshot, screenshot.id],
  );

  const resetDrawingRef = useRef<() => void>(() => {});
  const draftItemRefForDraw = useRef<AnnotationItem | null>(null);

  const navigateByOffset = useCallback(
    (offset: -1 | 1) => {
      if (!navList) return;
      const target = navList[currentIndex + offset];
      if (target) {
        void navigateToScreenshot(target.id);
      }
    },
    [navList, currentIndex, navigateToScreenshot],
  );

  const {
    draftItem,
    textDraft,
    setTextDraft,
    resetDrawing,
    handlePointerDown,
    handlePointerMove,
    finishDrag,
    commitTextDraft,
  } = useAnnotatorDrawing({
    stageRef,
    activeTool,
    color,
    spacePressed,
    setSpacePressed,
    items,
    itemsRef,
    commitNewItems,
    selectedId,
    setSelectedId,
    quickMode,
    zoomRef,
    applyZoom,
    handleRequestClose,
    saveAndOptionallyClose,
    handleUndo,
    handleRedo,
    handleDeleteSelected,
    navListLength: navList?.length ?? 0,
    currentIndex,
    hasPrev,
    hasNext,
    navigateByOffset,
  });
  resetDrawingRef.current = resetDrawing;
  draftItemRefForDraw.current = draftItem;

  useEffect(() => {
    drawRedactionsPreview();
  }, [draftItem, drawRedactionsPreview]);

  const renderedItems = draftItem ? [...items, draftItem] : items;

  const tools: Array<{ id: AnnotatorTool; label: string }> = [
    { id: "select", label: s.annotatorToolSelect },
    { id: "arrow", label: s.annotatorToolArrow },
    { id: "rect", label: s.annotatorToolRect },
    { id: "pen", label: s.annotatorToolPen },
    { id: "highlight", label: s.annotatorToolHighlight },
    { id: "text", label: s.annotatorToolText },
    { id: "redact_pixel", label: s.annotatorToolRedactPixel },
    { id: "redact_solid", label: s.annotatorToolRedactSolid },
  ];

  const dialogNode = (
    <div
      className={quickMode ? "annotator-hud" : "annotator-overlay"}
      role="dialog"
      aria-modal={!quickMode}
      aria-label={s.annotatorTitle}
      onClick={(e) => {
        if (!quickMode && e.target === e.currentTarget) {
          handleRequestClose();
        }
      }}
    >
      <div className="annotator-dialog" ref={dialogRef}>
        <AnnotatorHeader
          screenshot={screenshot}
          navList={navList}
          currentIndex={currentIndex}
          quickMode={quickMode}
          markupOpen={markupOpen}
          aiEnabled={aiEnabled}
          describing={describing}
          armedDelete={armedDelete}
          confirmDiscard={confirmDiscard}
          saveError={saveError}
          saving={saving}
          s={s}
          onToggleMarkup={() => {
            setMarkupOpen((open) => {
              const next = !open;
              if (next && tool === "select") {
                setTool("arrow");
              }
              if (!next) {
                setSelectedId(null);
                setTextDraft(null);
              }
              return next;
            });
          }}
          onJumpToAudio={onJumpToAudio}
          onCopyImage={
            onCopyImage
              ? () => {
                  void (async () => {
                    const saved = await ensureSavedBeforeAction();
                    if (saved) onCopyImage(screenshot.id);
                  })();
                }
              : undefined
          }
          onDescribeAi={
            onDescribeAi
              ? () => {
                  void (async () => {
                    setDescribing(true);
                    awaitingAiCaptionRef.current = true;
                    try {
                      const saved = await ensureSavedBeforeAction();
                      if (!saved) {
                        awaitingAiCaptionRef.current = false;
                        return;
                      }
                      await onDescribeAi(screenshot.id);
                    } catch {
                      awaitingAiCaptionRef.current = false;
                    } finally {
                      setDescribing(false);
                    }
                  })();
                }
              : undefined
          }
          onSetStatus={onSetStatus}
          onDeleteClick={
            onDelete
              ? () => {
                  if (!armedDelete) {
                    setArmedDelete(true);
                    return;
                  }
                  setArmedDelete(false);
                  const deletedId = screenshot.id;
                  if (navList && onSelectScreenshot && navList.length > 1) {
                    const nextIdx =
                      currentIndex + 1 < navList.length
                        ? currentIndex + 1
                        : currentIndex - 1;
                    if (nextIdx >= 0 && navList[nextIdx]) {
                      onSelectScreenshot(navList[nextIdx].id);
                    } else {
                      onClose();
                    }
                  } else {
                    onClose();
                  }
                  onDelete(deletedId);
                }
              : undefined
          }
          onRequestClose={handleRequestClose}
          onCancelDiscard={() => setConfirmDiscard(false)}
          onConfirmDiscard={() => {
            isDirtyRef.current = false;
            setConfirmDiscard(false);
            onClose();
          }}
          onSaveAndClose={() => void saveAndOptionallyClose(true)}
        />

        {markupOpen && (
          <AnnotatorToolbar
            tools={tools}
            tool={tool}
            setTool={setTool}
            color={color}
            setColor={setColor}
            canUndo={history.length > 0}
            canRedo={redoStack.length > 0}
            hasSelection={Boolean(selectedId)}
            s={s}
            onUndo={handleUndo}
            onRedo={handleRedo}
            onDeleteSelected={handleDeleteSelected}
          />
        )}

        <div
          ref={bodyRef}
          className={`annotator-body${zoom > MIN_ZOOM && (activeTool === "select" || spacePressed) ? " is-pannable" : ""}${isPanning ? " is-panning" : ""}`}
          onPointerDown={handleBodyPointerDown}
          onPointerMove={handleBodyPointerMove}
          onPointerUp={handleBodyPointerUp}
          onPointerCancel={handleBodyPointerUp}
          onDoubleClick={handleBodyDoubleClick}
        >
          <div
            ref={stageRef}
            className="annotator-stage"
            style={{
              ...(stageW > 0 && stageH > 0
                ? { width: `${stageW}px`, height: `${stageH}px` }
                : { aspectRatio: `${imgW} / ${imgH}` }),
              transform: `translate3d(${pan.x}px, ${pan.y}px, 0) scale(${zoom})`,
            }}
          >
            {imgUrl && (
              <img
                ref={imgRef}
                crossOrigin="anonymous"
                src={imgUrl}
                alt={screenshot.caption || screenshot.window_title || "Screenshot"}
                draggable={false}
                onLoad={drawRedactionsPreview}
              />
            )}
            <canvas ref={pixelCanvasRef} className="annotator-redact-canvas" />
            <AnnotationSvgLayer
              activeTool={activeTool}
              markupOpen={markupOpen}
              spacePressed={spacePressed}
              imgW={imgW}
              imgH={imgH}
              arrowMarkerId={arrowMarkerId}
              renderedItems={renderedItems}
              selectedId={selectedId}
              onSelectId={setSelectedId}
              onPointerDown={handlePointerDown}
              onPointerMove={handlePointerMove}
              onFinishDrag={finishDrag}
            />

            {textDraft && (
              <div
                className="annotator-text-popover"
                onPointerDown={(e) => e.stopPropagation()}
                style={{
                  left: `${Math.min(75, Math.max(2, textDraft.x * 100))}%`,
                  top: `${Math.min(85, Math.max(2, textDraft.y * 100))}%`,
                  transform: zoom > 1 ? `scale(${1 / zoom})` : undefined,
                  transformOrigin: "top left",
                }}
              >
                <input
                  type="text"
                  autoFocus
                  aria-label={s.annotatorTextInputLabel}
                  value={textDraft.value}
                  placeholder={s.annotatorTextPrompt}
                  onChange={(e) =>
                    setTextDraft((prev) =>
                      prev ? { ...prev, value: e.target.value } : null,
                    )
                  }
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      e.stopPropagation();
                      commitTextDraft();
                    } else if (e.key === "Escape") {
                      e.preventDefault();
                      e.stopPropagation();
                      setTextDraft(null);
                    }
                  }}
                  onBlur={commitTextDraft}
                />
              </div>
            )}
          </div>

          {navList && (
            <>
              <button
                type="button"
                className="annotator-nav annotator-nav--prev"
                aria-label={s.annotatorPrev}
                title={s.annotatorPrev}
                disabled={!hasPrev}
                onClick={() => {
                  if (hasPrev) {
                    void navigateToScreenshot(navList[currentIndex - 1].id);
                  }
                }}
              >
                <IconChevronLeft />
              </button>
              <button
                type="button"
                className="annotator-nav annotator-nav--next"
                aria-label={s.annotatorNext}
                title={s.annotatorNext}
                disabled={!hasNext}
                onClick={() => {
                  if (hasNext) {
                    void navigateToScreenshot(navList[currentIndex + 1].id);
                  }
                }}
              >
                <IconChevronRight />
              </button>
            </>
          )}

          <AnnotatorZoomControls
            zoom={zoom}
            zoomRef={zoomRef}
            applyZoom={applyZoom}
            s={s}
          />
        </div>

        <AnnotatorFooter
          navList={navList}
          activeScreenshotId={screenshot.id}
          activeThumbRef={activeThumbRef}
          audioBaseUrl={audioBaseUrl}
          conversationId={conversationId}
          caption={caption}
          quickMode={quickMode}
          saving={saving}
          s={s}
          onNavigate={(id) => void navigateToScreenshot(id)}
          onCaptionChange={(value) => {
            isDirtyRef.current = true;
            setCaption(value);
          }}
          onSave={() => void saveAndOptionallyClose(true)}
        />
      </div>
    </div>
  );

  if (!quickMode && typeof document !== "undefined") {
    return createPortal(dialogNode, document.body);
  }
  return dialogNode;
}
