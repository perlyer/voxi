import type { PointerEvent as ReactPointerEvent } from "react";

import type { AnnotationItem } from "../../model";
import { normBox, PALETTE, polylineToSvgPoints, type AnnotatorTool } from "./geometry";

export interface AnnotationSvgLayerProps {
  activeTool: AnnotatorTool;
  markupOpen: boolean;
  spacePressed: boolean;
  imgW: number;
  imgH: number;
  arrowMarkerId: string;
  renderedItems: readonly AnnotationItem[];
  selectedId: string | null;
  onSelectId: (id: string) => void;
  onPointerDown: (e: ReactPointerEvent<SVGSVGElement>) => void;
  onPointerMove: (e: ReactPointerEvent<SVGSVGElement>) => void;
  onFinishDrag: () => void;
}

export function AnnotationSvgLayer({
  activeTool,
  markupOpen,
  spacePressed,
  imgW,
  imgH,
  arrowMarkerId,
  renderedItems,
  selectedId,
  onSelectId,
  onPointerDown,
  onPointerMove,
  onFinishDrag,
}: AnnotationSvgLayerProps) {
  return (
            <svg
              className={`annotator-svg${activeTool === "select" ? " is-select" : ""}${spacePressed ? " is-pan-override" : ""}`}
              viewBox={`0 0 ${imgW} ${imgH}`}
              onPointerDown={onPointerDown}
              onPointerMove={onPointerMove}
              onPointerUp={onFinishDrag}
              onPointerCancel={onFinishDrag}
            >
              <defs>
                {PALETTE.map((hex) => (
                  <marker
                    key={hex}
                    id={`${arrowMarkerId}-${hex.slice(1)}`}
                    markerWidth="6"
                    markerHeight="6"
                    refX="5"
                    refY="3"
                    orient="auto"
                  >
                    <path d="M0,0 L6,3 L0,6 Z" fill={hex} />
                  </marker>
                ))}
              </defs>

              {renderedItems.map((item) => {
                const isSel = item.id === selectedId;
                const onSelect = (e: React.PointerEvent) => {
                  if (activeTool === "select" && markupOpen) {
                    e.stopPropagation();
                    onSelectId(item.id);
                  }
                };
                const baseDim = Math.max(imgW, imgH);
                if (item.kind === "arrow") {
                  const markerHex = PALETTE.includes(item.color as (typeof PALETTE)[number])
                    ? item.color.slice(1)
                    : PALETTE[0].slice(1);
                  return (
                    <line
                      key={item.id}
                      x1={item.x1 * imgW}
                      y1={item.y1 * imgH}
                      x2={item.x2 * imgW}
                      y2={item.y2 * imgH}
                      stroke={item.color}
                      strokeWidth={Math.max(3, item.stroke_width * baseDim)}
                      strokeLinecap="round"
                      markerEnd={`url(#${arrowMarkerId}-${markerHex})`}
                      className={isSel ? "is-selected" : undefined}
                      onPointerDown={onSelect}
                    />
                  );
                }
                if (item.kind === "rect") {
                  const box = normBox(item.x, item.y, item.w, item.h);
                  return (
                    <rect
                      key={item.id}
                      x={box.x * imgW}
                      y={box.y * imgH}
                      width={box.w * imgW}
                      height={box.h * imgH}
                      fill="none"
                      stroke={item.color}
                      strokeWidth={Math.max(2.5, item.stroke_width * baseDim)}
                      className={isSel ? "is-selected" : undefined}
                      onPointerDown={onSelect}
                    />
                  );
                }
                if (item.kind === "pen" || item.kind === "highlight") {
                  const isHi = item.kind === "highlight";
                  return (
                    <polyline
                      key={item.id}
                      fill="none"
                      stroke={item.color}
                      strokeOpacity={isHi ? 0.38 : 1}
                      strokeWidth={Math.max(isHi ? 14 : 3, item.stroke_width * baseDim)}
                      strokeLinecap="round"
                      strokeLinejoin="round"
                      points={polylineToSvgPoints(item.points, imgW, imgH)}
                      className={isSel ? "is-selected" : undefined}
                      onPointerDown={onSelect}
                    />
                  );
                }
                if (item.kind === "redact") {
                  const box = normBox(item.x, item.y, item.w, item.h);
                  return (
                    <rect
                      key={item.id}
                      x={box.x * imgW}
                      y={box.y * imgH}
                      width={box.w * imgW}
                      height={box.h * imgH}
                      fill="transparent"
                      stroke={isSel ? "#ff6b00" : "rgba(255,255,255,0.35)"}
                      strokeDasharray="6 4"
                      strokeWidth={Math.max(1.5, baseDim * 0.0015)}
                      onPointerDown={onSelect}
                    />
                  );
                }
                if (item.kind === "text") {
                  const fontSize = Math.max(16, item.font_size * baseDim);
                  return (
                    <g
                      key={item.id}
                      className={isSel ? "is-selected" : undefined}
                      onPointerDown={onSelect}
                    >
                      <rect
                        x={item.x * imgW - 4}
                        y={item.y * imgH - fontSize * 1.1}
                        width={Math.max(fontSize * 2.5, item.text.length * fontSize * 0.65 + 12)}
                        height={fontSize * 1.5}
                        rx={3}
                        fill="rgba(10,10,12,0.88)"
                        stroke={item.color}
                        strokeWidth={Math.max(1.5, baseDim * 0.0015)}
                      />
                      <text
                        x={item.x * imgW + 4}
                        y={item.y * imgH}
                        fill={item.color}
                        fontSize={fontSize}
                        fontFamily="JetBrains Mono, SF Mono, monospace"
                      >
                        {item.text}
                      </text>
                    </g>
                  );
                }
                return null;
              })}
            </svg>
  );
}
