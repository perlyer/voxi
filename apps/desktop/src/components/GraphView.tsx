import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";

import * as api from "../api";
import { getStrings } from "../i18n";
import {
  formatMmSs,
  formatRecordingDateTime,
  type BatchProgressView,
  type EntityKind,
  type GraphConversationLink,
  type GraphConversationNode,
  type GraphEntityNode,
  type KnowledgeGraphView,
} from "../model";
import { IconClose, IconSearch, IconSparkles } from "./icons";

export interface GraphViewProps {
  refreshKey: string | number;
  uiLanguage?: string;
  aiConfigured?: boolean;
  analyzingConversationId?: string | null;
  batchProgress?: BatchProgressView | null;
  onOpenRecording: (conversationId: string) => void;
  onAnalyzeRecording?: (conversationId: string) => void;
  onBatchAnalyze?: () => void;
  onCancelBatch?: () => void;
  onOpenSettings?: () => void;
}

type SelectedNode =
  | { type: "entity"; id: number }
  | { type: "conversation"; id: string };

interface LayoutNode {
  key: string;
  type: "entity" | "conversation";
  id: number | string;
  label: string;
  x: number;
  y: number;
  vx: number;
  vy: number;
  radius: number;
  analyzed: boolean;
}

const ENTITY_KINDS: readonly EntityKind[] = [
  "project",
  "person",
  "company",
  "topic",
];

function entityKey(id: number): string {
  return `e:${id}`;
}

function callKey(id: string): string {
  return `c:${id}`;
}

function truncateLabel(text: string, maxLen: number): string {
  const chars = Array.from(text);
  if (chars.length <= maxLen) {
    return text;
  }
  return `${chars.slice(0, maxLen - 1).join("")}…`;
}

function computeFitTransform(
  nodes: readonly LayoutNode[],
  width: number,
  height: number,
  topClearance = 56,
): { zoom: number; pan: { x: number; y: number } } {
  if (nodes.length === 0 || width <= 0 || height <= 0) {
    return { zoom: 1, pan: { x: 0, y: 0 } };
  }
  let minX = Infinity;
  let maxX = -Infinity;
  let minY = Infinity;
  let maxY = -Infinity;
  for (const node of nodes) {
    const pad = node.radius + 26;
    if (node.x - pad < minX) minX = node.x - pad;
    if (node.x + pad > maxX) maxX = node.x + pad;
    if (node.y - pad < minY) minY = node.y - pad;
    if (node.y + pad > maxY) maxY = node.y + pad;
  }
  const usableH = Math.max(120, height - topClearance);
  const spanX = Math.max(140, maxX - minX);
  const spanY = Math.max(140, maxY - minY);
  const margin = 0.82;
  const fitZoom = Math.min(
    1.25,
    Math.max(0.42, Math.min((width * margin) / spanX, (usableH * margin) / spanY)),
  );
  const midX = (minX + maxX) / 2;
  const midY = (minY + maxY) / 2;
  return {
    zoom: fitZoom,
    pan: { x: -midX * fitZoom, y: -midY * fitZoom + topClearance / 2 },
  };
}

function computeGraphLayout(
  graph: KnowledgeGraphView,
): { nodes: LayoutNode[]; positions: Map<string, { x: number; y: number }> } {
  const nodes: LayoutNode[] = [];
  const entityCount = graph.entities.length;
  const callCount = graph.conversations.length;
  const layoutScale = Math.max(1, Math.sqrt((entityCount + callCount) / 10));

  graph.entities.forEach((entity, index) => {
    const angle = (index / Math.max(1, entityCount)) * Math.PI * 2 - Math.PI / 2;
    const baseRing = entityCount > 10 && index % 2 === 1 ? 135 : 195;
    const ring = baseRing * layoutScale;
    const radius = 7 + Math.min(9, entity.conversation_count * 1.8);
    nodes.push({
      key: entityKey(entity.id),
      type: "entity",
      id: entity.id,
      label: entity.name,
      x: Math.cos(angle) * ring,
      y: Math.sin(angle) * ring,
      vx: 0,
      vy: 0,
      radius,
      analyzed: true,
    });
  });

  const connectedCallIds = new Set<string>();
  for (const link of graph.links) {
    connectedCallIds.add(link.source_id);
    connectedCallIds.add(link.target_id);
  }
  const connectedCalls = graph.conversations.filter(
    (c) => c.entity_ids.length > 0 || connectedCallIds.has(c.conversation_id),
  );
  const isolatedCalls = graph.conversations.filter(
    (c) => c.entity_ids.length === 0 && !connectedCallIds.has(c.conversation_id),
  );

  connectedCalls.forEach((conv, index) => {
    const angle =
      (index / Math.max(1, connectedCalls.length)) * Math.PI * 2 + 0.35;
    const baseRing =
      connectedCalls.length <= 3 ? 90 : 130 + (index % 3) * 34;
    const ring = baseRing * layoutScale;
    nodes.push({
      key: callKey(conv.conversation_id),
      type: "conversation",
      id: conv.conversation_id,
      label: conv.title,
      x: Math.cos(angle) * ring,
      y: Math.sin(angle) * ring,
      vx: 0,
      vy: 0,
      radius: conv.has_analysis ? 5.5 : 4,
      analyzed: conv.has_analysis,
    });
  });

  isolatedCalls.forEach((conv, index) => {
    const angle =
      (index / Math.max(1, isolatedCalls.length)) * Math.PI * 2 - 0.6;
    const ring = 250 * layoutScale;
    nodes.push({
      key: callKey(conv.conversation_id),
      type: "conversation",
      id: conv.conversation_id,
      label: conv.title,
      x: Math.cos(angle) * ring,
      y: Math.sin(angle) * ring,
      vx: 0,
      vy: 0,
      radius: conv.has_analysis ? 5.5 : 4,
      analyzed: conv.has_analysis,
    });
  });

  const nodeMap = new Map<string, LayoutNode>();
  for (const node of nodes) {
    nodeMap.set(node.key, node);
  }

  const edges: Array<{ a: string; b: string; ideal: number; strength: number }> =
    [];
  for (const conv of graph.conversations) {
    for (const eid of conv.entity_ids) {
      if (nodeMap.has(entityKey(eid))) {
        edges.push({
          a: callKey(conv.conversation_id),
          b: entityKey(eid),
          ideal: 105 * layoutScale,
          strength: 0.06,
        });
      }
    }
  }
  for (const link of graph.links) {
    if (nodeMap.has(callKey(link.source_id)) && nodeMap.has(callKey(link.target_id))) {
      edges.push({
        a: callKey(link.source_id),
        b: callKey(link.target_id),
        ideal: 125 * layoutScale,
        strength: 0.04,
      });
    }
  }

  // Deterministic force relaxation so linked clusters settle evenly.
  const iterations = Math.min(125, 45 + nodes.length * 2);
  const repulseStrength = 1350 * layoutScale * layoutScale;
  for (let iter = 0; iter < iterations; iter += 1) {
    for (let i = 0; i < nodes.length; i += 1) {
      const a = nodes[i];
      for (let j = i + 1; j < nodes.length; j += 1) {
        const b = nodes[j];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let distSq = dx * dx + dy * dy;
        if (distSq < 1) {
          dx = 1;
          dy = 0.5;
          distSq = 1.25;
        }
        const minDist = a.radius + b.radius + 58 * layoutScale;
        if (distSq < minDist * minDist * 3.5) {
          const dist = Math.sqrt(distSq);
          const repulse = repulseStrength / distSq;
          const fx = (dx / dist) * repulse;
          const fy = (dy / dist) * repulse;
          a.vx -= fx;
          a.vy -= fy;
          b.vx += fx;
          b.vy += fy;
        }
      }
    }

    for (const edge of edges) {
      const a = nodeMap.get(edge.a);
      const b = nodeMap.get(edge.b);
      if (!a || !b) continue;
      const dx = b.x - a.x;
      const dy = b.y - a.y;
      const dist = Math.max(1, Math.hypot(dx, dy));
      const delta = (dist - edge.ideal) * edge.strength;
      const fx = (dx / dist) * delta;
      const fy = (dy / dist) * delta;
      a.vx += fx;
      a.vy += fy;
      b.vx -= fx;
      b.vy -= fy;
    }

    for (const node of nodes) {
      node.vx += -node.x * 0.014;
      node.vy += -node.y * 0.014;
      node.x += node.vx * 0.65;
      node.y += node.vy * 0.65;
      node.vx *= 0.55;
      node.vy *= 0.55;
    }
  }

  const positions = new Map<string, { x: number; y: number }>();
  for (const node of nodes) {
    positions.set(node.key, { x: node.x, y: node.y });
  }
  return { nodes, positions };
}

export function GraphView({
  refreshKey,
  uiLanguage = "ru",
  aiConfigured = false,
  analyzingConversationId = null,
  batchProgress = null,
  onOpenRecording,
  onAnalyzeRecording,
  onBatchAnalyze,
  onCancelBatch,
  onOpenSettings,
}: GraphViewProps) {
  const lang = uiLanguage;
  const s = getStrings(lang).graph;

  const [searchInput, setSearchInput] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const [kindFilter, setKindFilter] = useState<EntityKind | null>(null);
  const [hideUnanalyzed, setHideUnanalyzed] = useState(false);
  const [rawGraph, setRawGraph] = useState<KnowledgeGraphView>({
    entities: [],
    conversations: [],
    links: [],
  });
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<SelectedNode | null>(null);
  const [hoveredKey, setHoveredKey] = useState<string | null>(null);
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const zoomRef = useRef(zoom);
  zoomRef.current = zoom;
  const panRef = useRef(pan);
  panRef.current = pan;
  const [draggedPositions, setDraggedPositions] = useState<
    Record<string, { x: number; y: number }>
  >({});

  const [hudHeight, setHudHeight] = useState(44);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const hudRef = useRef<HTMLElement>(null);
  const searchBoxRef = useRef<HTMLDivElement>(null);
  const userMovedCameraRef = useRef(false);
  const renderCanvasRef = useRef<() => void>(() => {});
  const dragStateRef = useRef<{
    mode: "pan" | "node";
    nodeKey?: string;
    startClientX: number;
    startClientY: number;
    startOriginX: number;
    startOriginY: number;
    moved: boolean;
  } | null>(null);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setDebouncedQuery(searchInput.trim());
    }, 180);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(null);
    api
      .getKnowledgeGraph(debouncedQuery, kindFilter)
      .then((data) => {
        if (cancelled) return;
        setRawGraph(data);
        setDraggedPositions((prev) => {
          const validKeys = new Set<string>([
            ...data.entities.map((e) => `e:${e.id}`),
            ...data.conversations.map((c) => `c:${c.conversation_id}`),
          ]);
          const next: Record<string, { x: number; y: number }> = {};
          let changed = false;
          for (const [k, pos] of Object.entries(prev)) {
            if (validKeys.has(k)) {
              next[k] = pos;
            } else {
              changed = true;
            }
          }
          return changed ? next : prev;
        });
        setLoading(false);
        setSelected((prev) => {
          if (!prev) return null;
          if (
            prev.type === "entity" &&
            data.entities.some((e) => e.id === prev.id)
          ) {
            return prev;
          }
          if (
            prev.type === "conversation" &&
            data.conversations.some((c) => c.conversation_id === prev.id)
          ) {
            return prev;
          }
          return null;
        });
      })
      .catch((err) => {
        if (cancelled) return;
        setError(String(err));
        setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [debouncedQuery, kindFilter, refreshKey]);

  // Close quick-results or floating inspector on Escape / outside click.
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (document.querySelector('[role="dialog"][aria-modal="true"]') !== null) {
        return;
      }
      if (searchOpen) {
        setSearchOpen(false);
      } else if (selected !== null) {
        setSelected(null);
      }
    };
    const handlePointerDownOutside = (e: MouseEvent) => {
      if (
        searchBoxRef.current &&
        !searchBoxRef.current.contains(e.target as Node)
      ) {
        setSearchOpen(false);
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("mousedown", handlePointerDownOutside);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("mousedown", handlePointerDownOutside);
    };
  }, [searchOpen, selected]);

  const graph = useMemo<KnowledgeGraphView>(() => {
    if (!hideUnanalyzed) {
      return rawGraph;
    }
    const conversations = rawGraph.conversations.filter((c) => c.has_analysis);
    const visibleIds = new Set(conversations.map((c) => c.conversation_id));
    const counts = new Map<number, number>();
    for (const c of conversations) {
      for (const eid of c.entity_ids) {
        counts.set(eid, (counts.get(eid) ?? 0) + 1);
      }
    }
    return {
      entities: rawGraph.entities
        .filter((e) => (counts.get(e.id) ?? 0) > 0)
        .map((e) => ({
          ...e,
          conversation_count: counts.get(e.id) ?? 0,
        })),
      conversations,
      links: rawGraph.links.filter(
        (l) => visibleIds.has(l.source_id) && visibleIds.has(l.target_id),
      ),
    };
  }, [rawGraph, hideUnanalyzed]);

  const layout = useMemo(() => computeGraphLayout(graph), [graph]);

  // Reset camera auto-fit when filters change (not on background refreshKey updates).
  useEffect(() => {
    userMovedCameraRef.current = false;
  }, [debouncedQuery, kindFilter, hideUnanalyzed]);

  // Auto-fit camera cleanly across the full viewport when graph loads unless user moved camera.
  useEffect(() => {
    if (userMovedCameraRef.current) return;
    const wrap = wrapRef.current;
    const width = Math.max(1, wrap?.clientWidth ?? 800);
    const height = Math.max(1, wrap?.clientHeight ?? 600);
    const topClearance = Math.max(56, (hudRef.current?.offsetHeight ?? 56) + 12);
    const fit = computeFitTransform(layout.nodes, width, height, topClearance);
    setZoom(fit.zoom);
    setPan(fit.pan);
  }, [layout]);

  const mergedPositions = useMemo(() => {
    const out = new Map(layout.positions);
    for (const [k, pos] of Object.entries(draggedPositions)) {
      out.set(k, pos);
    }
    return out;
  }, [layout.positions, draggedPositions]);

  const entityMap = useMemo(() => {
    const map = new Map<number, GraphEntityNode>();
    for (const e of graph.entities) {
      map.set(e.id, e);
    }
    return map;
  }, [graph.entities]);

  const conversationMap = useMemo(() => {
    const map = new Map<string, GraphConversationNode>();
    for (const c of graph.conversations) {
      map.set(c.conversation_id, c);
    }
    return map;
  }, [graph.conversations]);

  const selectedKey =
    selected === null
      ? null
      : selected.type === "entity"
        ? entityKey(selected.id)
        : callKey(selected.id);

  // Focus camera gently on a chosen node without jarring jumps.
  const focusNode = (target: SelectedNode) => {
    setSelected(target);
    const key =
      target.type === "entity" ? entityKey(target.id) : callKey(target.id);
    const pos = mergedPositions.get(key);
    if (pos) {
      userMovedCameraRef.current = true;
      const nextZoom = Math.max(zoom, 0.95);
      setZoom(nextZoom);
      setPan({ x: -pos.x * nextZoom - 120, y: -pos.y * nextZoom });
    }
  };

  // Draw the Obsidian-inspired monochrome knowledge graph onto canvas.
  useEffect(() => {
    const canvas = canvasRef.current;
    const wrap = wrapRef.current;
    if (!canvas || !wrap) {
      renderCanvasRef.current = () => {};
      return;
    }

    const render = () => {
      const ctx = canvas.getContext("2d");
      if (!ctx) return;

      const width = Math.max(1, wrap.clientWidth);
      const height = Math.max(1, wrap.clientHeight);
      const topClearance = Math.max(56, (hudRef.current?.offsetHeight ?? 56) + 12);
      const dpr = Math.min(2, window.devicePixelRatio || 1);
      const targetW = Math.round(width * dpr);
      const targetH = Math.round(height * dpr);

      if (canvas.width !== targetW || canvas.height !== targetH) {
        canvas.width = targetW;
        canvas.height = targetH;
      }

      ctx.save();
      ctx.scale(dpr, dpr);
      ctx.clearRect(0, 0, width, height);

      const cx = width / 2 + pan.x;
      const cy = height / 2 + pan.y;

      // Subtle monochrome dot-grid texture.
      const step = 40 * zoom;
      ctx.fillStyle = "rgba(255, 255, 255, 0.04)";
      const offsetX = ((cx % step) + step) % step;
      const offsetY = ((cy % step) + step) % step;
      for (let gx = offsetX; gx < width; gx += step) {
        for (let gy = offsetY; gy < height; gy += step) {
          ctx.fillRect(gx, gy, 1, 1);
        }
      }

      const focusKey = hoveredKey ?? selectedKey;
      const neighborKeys = new Set<string>();
      if (focusKey) {
        neighborKeys.add(focusKey);
        for (const conv of graph.conversations) {
          const cKey = callKey(conv.conversation_id);
          for (const eid of conv.entity_ids) {
            const eKey = entityKey(eid);
            if (focusKey === cKey) neighborKeys.add(eKey);
            if (focusKey === eKey) neighborKeys.add(cKey);
          }
        }
        for (const link of graph.links) {
          const aKey = callKey(link.source_id);
          const bKey = callKey(link.target_id);
          if (focusKey === aKey) neighborKeys.add(bKey);
          if (focusKey === bKey) neighborKeys.add(aKey);
        }
      }

      // Draw entity <-> conversation edges in monochrome Obsidian style.
      for (const conv of graph.conversations) {
        const cKey = callKey(conv.conversation_id);
        const cPos = mergedPositions.get(cKey);
        if (!cPos) continue;
        for (const eid of conv.entity_ids) {
          const eKey = entityKey(eid);
          const ePos = mergedPositions.get(eKey);
          if (!ePos) continue;
          const active =
            focusKey !== null && (focusKey === cKey || focusKey === eKey);
          ctx.strokeStyle = active
            ? "rgba(255, 255, 255, 0.58)"
            : focusKey
              ? "rgba(255, 255, 255, 0.035)"
              : "rgba(255, 255, 255, 0.14)";
          ctx.lineWidth = active ? 1.35 : 0.85;
          ctx.beginPath();
          ctx.moveTo(cx + cPos.x * zoom, cy + cPos.y * zoom);
          ctx.lineTo(cx + ePos.x * zoom, cy + ePos.y * zoom);
          ctx.stroke();
        }
      }

      // Draw conversation <-> conversation links (solid delicate lines).
      for (const link of graph.links) {
        const aKey = callKey(link.source_id);
        const bKey = callKey(link.target_id);
        const aPos = mergedPositions.get(aKey);
        const bPos = mergedPositions.get(bKey);
        if (!aPos || !bPos) continue;
        const active =
          focusKey !== null && (focusKey === aKey || focusKey === bKey);
        ctx.strokeStyle = active
          ? "rgba(255, 255, 255, 0.7)"
          : focusKey
            ? "rgba(255, 255, 255, 0.04)"
            : "rgba(255, 255, 255, 0.22)";
        ctx.lineWidth = active
          ? 1.6
          : Math.min(1.5, 0.8 + link.weight * 0.25);
        ctx.beginPath();
        ctx.moveTo(cx + aPos.x * zoom, cy + aPos.y * zoom);
        ctx.lineTo(cx + bPos.x * zoom, cy + bPos.y * zoom);
        ctx.stroke();
      }

      const orderedNodes = [
        ...layout.nodes.filter((n) => n.type === "conversation"),
        ...layout.nodes.filter((n) => n.type === "entity"),
      ];

      const labelCandidates: Array<{
        node: LayoutNode;
        sx: number;
        sy: number;
        r: number;
        isSelected: boolean;
        isHovered: boolean;
        isNeighbor: boolean;
        dimmed: boolean;
      }> = [];

      for (const node of orderedNodes) {
        const pos = mergedPositions.get(node.key);
        if (!pos) continue;
        const sx = cx + pos.x * zoom;
        const sy = cy + pos.y * zoom;
        const r = node.radius * Math.max(0.75, Math.min(1.45, zoom));
        const isSelected = selectedKey === node.key;
        const isHovered = hoveredKey === node.key;
        const isNeighbor = neighborKeys.has(node.key);
        const dimmed = focusKey !== null && !isSelected && !isHovered && !isNeighbor;

        ctx.save();
        if (dimmed) {
          ctx.globalAlpha = 0.16;
        }

        if (isSelected || isHovered) {
          ctx.beginPath();
          ctx.arc(sx, sy, r + 4.5, 0, Math.PI * 2);
          ctx.strokeStyle = isSelected ? "#ff6b00" : "rgba(255, 255, 255, 0.45)";
          ctx.lineWidth = isSelected ? 2 : 1.25;
          ctx.stroke();
        }

        ctx.beginPath();
        ctx.arc(sx, sy, r, 0, Math.PI * 2);
        if (isSelected || isHovered) {
          ctx.fillStyle = "#ffffff";
        } else if (isNeighbor) {
          ctx.fillStyle = "#e4e4e7";
        } else if (node.type === "entity") {
          ctx.fillStyle = "#d4d4d8";
        } else {
          ctx.fillStyle = node.analyzed ? "#8b8e98" : "#4a4d55";
        }
        ctx.fill();
        ctx.restore();

        const showLabel =
          isSelected ||
          isHovered ||
          isNeighbor ||
          layout.nodes.length <= 16 ||
          zoom >= 0.8 ||
          node.type === "entity";

        if (showLabel) {
          labelCandidates.push({
            node,
            sx,
            sy,
            r,
            isSelected,
            isHovered,
            isNeighbor,
            dimmed,
          });
        }
      }

      // Draw labels in priority order (focus first, then entities, then calls) and skip overlaps.
      labelCandidates.sort((a, b) => {
        const score = (c: typeof a) =>
          c.isSelected || c.isHovered
            ? 3
            : c.node.type === "entity"
              ? 2
              : c.isNeighbor
                ? 1
                : 0;
        return score(b) - score(a);
      });

      const placedRects: Array<{ x: number; y: number; w: number; h: number }> = [
        { x: 0, y: 0, w: width, h: topClearance },
      ];
      const overlapsPlaced = (rect: {
        x: number;
        y: number;
        w: number;
        h: number;
      }) =>
        placedRects.some(
          (p) =>
            rect.x < p.x + p.w &&
            rect.x + rect.w > p.x &&
            rect.y < p.y + p.h &&
            rect.y + rect.h > p.y,
        );

      for (const item of labelCandidates) {
        const labelText = truncateLabel(
          item.node.label,
          item.node.type === "entity" ? 24 : 22,
        );
        ctx.save();
        if (item.dimmed) {
          ctx.globalAlpha = 0.16;
        }
        ctx.font =
          item.node.type === "entity"
            ? '600 11px "SF Mono", ui-monospace, monospace'
            : '400 10.5px -apple-system, BlinkMacSystemFont, sans-serif';
        ctx.textAlign = "center";
        ctx.textBaseline = "top";
        const boxW = Math.ceil(ctx.measureText(labelText).width) + 10;
        const boxH = 14;
        const belowRect = {
          x: item.sx - boxW / 2,
          y: item.sy + item.r + 5,
          w: boxW,
          h: boxH,
        };
        const aboveRect = {
          x: item.sx - boxW / 2,
          y: item.sy - item.r - 17,
          w: boxW,
          h: boxH,
        };

        let chosenRect: typeof belowRect | null = null;
        const belowFits =
          belowRect.y >= topClearance && belowRect.y + belowRect.h <= height - 4;
        const aboveFits =
          aboveRect.y >= topClearance && aboveRect.y + aboveRect.h <= height - 4;
        if (item.isSelected || item.isHovered) {
          chosenRect = belowFits ? belowRect : aboveFits ? aboveRect : belowRect;
        } else if (belowFits && !overlapsPlaced(belowRect)) {
          chosenRect = belowRect;
        } else if (aboveFits && !overlapsPlaced(aboveRect)) {
          chosenRect = aboveRect;
        }

        if (chosenRect) {
          placedRects.push(chosenRect);
          ctx.fillStyle =
            item.isSelected || item.isHovered
              ? "#ffffff"
              : item.node.type === "entity"
                ? "#d4d4d8"
                : "#9ca3af";
          ctx.fillText(labelText, item.sx, chosenRect.y);
        }
        ctx.restore();
      }

      ctx.restore();
    };

    renderCanvasRef.current = render;
    render();
  }, [graph, layout, mergedPositions, zoom, pan, selectedKey, hoveredKey]);

  // Mount-only ResizeObserver avoids recreating the observer on every pan/zoom frame.
  useEffect(() => {
    const wrap = wrapRef.current;
    const hud = hudRef.current;
    const updateHudHeight = () => {
      if (hudRef.current) {
        const nextH = Math.ceil(hudRef.current.offsetHeight);
        if (nextH > 0) {
          setHudHeight((prev) => (prev === nextH ? prev : nextH));
        }
      }
    };
    updateHudHeight();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => {
      updateHudHeight();
      renderCanvasRef.current();
    });
    if (wrap) observer.observe(wrap);
    if (hud) observer.observe(hud);
    return () => observer.disconnect();
  }, []);

  const hitTestNode = (clientX: number, clientY: number): LayoutNode | null => {
    const canvas = canvasRef.current;
    const wrap = wrapRef.current;
    if (!canvas || !wrap) return null;
    const rect = canvas.getBoundingClientRect();
    const px = clientX - rect.left;
    const py = clientY - rect.top;
    const width = Math.max(1, wrap.clientWidth);
    const height = Math.max(1, wrap.clientHeight);
    const cx = width / 2 + pan.x;
    const cy = height / 2 + pan.y;

    const orderedNodes = [
      ...layout.nodes.filter((n) => n.type === "conversation"),
      ...layout.nodes.filter((n) => n.type === "entity"),
    ];
    for (let i = orderedNodes.length - 1; i >= 0; i -= 1) {
      const node = orderedNodes[i];
      const pos = mergedPositions.get(node.key);
      if (!pos) continue;
      const sx = cx + pos.x * zoom;
      const sy = cy + pos.y * zoom;
      const r = node.radius * Math.max(0.75, Math.min(1.45, zoom)) + 7;
      if (Math.hypot(px - sx, py - sy) <= r) {
        return node;
      }
    }
    return null;
  };

  const handlePointerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0) return;
    setSearchOpen(false);
    const hit = hitTestNode(e.clientX, e.clientY);
    if (hit) {
      const pos = mergedPositions.get(hit.key) ?? { x: hit.x, y: hit.y };
      dragStateRef.current = {
        mode: "node",
        nodeKey: hit.key,
        startClientX: e.clientX,
        startClientY: e.clientY,
        startOriginX: pos.x,
        startOriginY: pos.y,
        moved: false,
      };
    } else {
      dragStateRef.current = {
        mode: "pan",
        startClientX: e.clientX,
        startClientY: e.clientY,
        startOriginX: pan.x,
        startOriginY: pan.y,
        moved: false,
      };
    }
    try {
      e.currentTarget.setPointerCapture?.(e.pointerId);
    } catch {
      // Ignore if pointer capture isn't supported.
    }
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const drag = dragStateRef.current;
    if (!drag) {
      const hit = hitTestNode(e.clientX, e.clientY);
      setHoveredKey(hit ? hit.key : null);
      return;
    }

    const dx = e.clientX - drag.startClientX;
    const dy = e.clientY - drag.startClientY;
    if (Math.hypot(dx, dy) > 4) {
      drag.moved = true;
    }

    if (drag.mode === "pan") {
      if (drag.moved) userMovedCameraRef.current = true;
      setPan({ x: drag.startOriginX + dx, y: drag.startOriginY + dy });
    } else if (drag.nodeKey) {
      const key = drag.nodeKey;
      setDraggedPositions((prev) => ({
        ...prev,
        [key]: {
          x: drag.startOriginX + dx / zoom,
          y: drag.startOriginY + dy / zoom,
        },
      }));
    }
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLCanvasElement>) => {
    const drag = dragStateRef.current;
    dragStateRef.current = null;
    try {
      e.currentTarget.releasePointerCapture?.(e.pointerId);
    } catch {
      // Ignore if pointer capture wasn't active.
    }

    if (drag && !drag.moved && e.type !== "pointercancel") {
      const hit = hitTestNode(e.clientX, e.clientY);
      if (hit) {
        if (hit.type === "entity") {
          setSelected({ type: "entity", id: hit.id as number });
        } else {
          setSelected({ type: "conversation", id: hit.id as string });
        }
      } else {
        setSelected(null);
      }
    }
  };

  const handleDoubleClick = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const hit = hitTestNode(e.clientX, e.clientY);
    if (hit && hit.type === "conversation") {
      onOpenRecording(hit.id as string);
    }
  };

  const selectedEntity: GraphEntityNode | null =
    selected?.type === "entity" ? (entityMap.get(selected.id) ?? null) : null;
  const selectedConversation: GraphConversationNode | null =
    selected?.type === "conversation"
      ? (conversationMap.get(selected.id) ?? null)
      : null;

  const entityChronicle: GraphConversationNode[] = useMemo(() => {
    if (!selectedEntity) return [];
    return graph.conversations
      .filter((c) => c.entity_ids.includes(selectedEntity.id))
      .sort((a, b) => b.created_at_ms - a.created_at_ms);
  }, [graph.conversations, selectedEntity]);

  const relatedLinksForConversation: Array<{
    link: GraphConversationLink;
    peer: GraphConversationNode;
  }> = useMemo(() => {
    if (!selectedConversation) return [];
    const items: Array<{
      link: GraphConversationLink;
      peer: GraphConversationNode;
    }> = [];
    for (const link of graph.links) {
      const peerId =
        link.source_id === selectedConversation.conversation_id
          ? link.target_id
          : link.target_id === selectedConversation.conversation_id
            ? link.source_id
            : null;
      if (!peerId) continue;
      const peer = conversationMap.get(peerId);
      if (peer) {
        items.push({ link, peer });
      }
    }
    return items;
  }, [graph.links, selectedConversation, conversationMap]);

  const trimmedInput = searchInput.trim().toLowerCase();
  const quickEntityHits = useMemo(() => {
    if (!trimmedInput) return [];
    return graph.entities
      .filter((e) => e.name.toLowerCase().includes(trimmedInput))
      .slice(0, 5);
  }, [graph.entities, trimmedInput]);

  const quickCallHits = useMemo(() => {
    if (!trimmedInput) return [];
    return graph.conversations
      .filter((c) => c.title.toLowerCase().includes(trimmedInput))
      .slice(0, 6);
  }, [graph.conversations, trimmedInput]);

  const hasFilters =
    debouncedQuery.length > 0 || kindFilter !== null || hideUnanalyzed;
  const isEmpty = graph.conversations.length === 0 && graph.entities.length === 0;
  const unanalyzedCount = useMemo(
    () => rawGraph.conversations.filter((c) => !c.has_analysis).length,
    [rawGraph.conversations],
  );

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || isEmpty) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const wrap = wrapRef.current;
      const curZoom = zoomRef.current;
      const curPan = panRef.current;
      const factor = e.deltaY < 0 ? 1.08 : 0.92;
      const nextZoom = Math.max(0.42, Math.min(2.6, curZoom * factor));
      if (wrap && nextZoom !== curZoom) {
        userMovedCameraRef.current = true;
        const rect = canvas.getBoundingClientRect();
        const width = Math.max(1, wrap.clientWidth);
        const height = Math.max(1, wrap.clientHeight);
        const px = e.clientX - rect.left;
        const py = e.clientY - rect.top;
        const wx = (px - width / 2 - curPan.x) / curZoom;
        const wy = (py - height / 2 - curPan.y) / curZoom;
        setPan({
          x: px - width / 2 - wx * nextZoom,
          y: py - height / 2 - wy * nextZoom,
        });
      }
      setZoom(nextZoom);
    };
    canvas.addEventListener("wheel", onWheel, { passive: false });
    return () => canvas.removeEventListener("wheel", onWheel);
  }, [isEmpty]);
  const showQuickResults =
    searchOpen &&
    trimmedInput.length > 0 &&
    (quickEntityHits.length > 0 || quickCallHits.length > 0);

  return (
    <section
      className="screen screen--graph"
      aria-label={s.screenLabel}
      style={{ "--graph-hud-offset": `${hudHeight}px` } as CSSProperties}
    >
      <div className="graph-canvas-wrap" ref={wrapRef}>
        {isEmpty && !loading ? (
          <div className="graph-empty">
            <h2>{hasFilters ? s.noMatchesTitle : s.emptyTitle}</h2>
            <p>{hasFilters ? s.noMatchesCopy : s.emptyCopy}</p>
          </div>
        ) : (
          <canvas
            ref={canvasRef}
            className={`graph-canvas${hoveredKey ? " is-hovering" : ""}`}
            onPointerDown={handlePointerDown}
            onPointerMove={handlePointerMove}
            onPointerUp={handlePointerUp}
            onPointerCancel={handlePointerUp}
            onPointerLeave={() => setHoveredKey(null)}
            onDoubleClick={handleDoubleClick}
          />
        )}
      </div>

      <header className="graph-hud" ref={hudRef}>
        <div className="graph-search-box" ref={searchBoxRef}>
          <div className="graph-search">
            <IconSearch />
            <input
              type="search"
              className="graph-search__input"
              aria-label={s.searchPlaceholder}
              placeholder={s.searchPlaceholder}
              value={searchInput}
              onFocus={() => setSearchOpen(true)}
              onChange={(e) => {
                setSearchInput(e.currentTarget.value);
                setSearchOpen(true);
              }}
            />
            {searchInput.length > 0 && (
              <button
                type="button"
                className="icon-btn icon-btn--xs"
                aria-label={s.clearSearch}
                onClick={() => {
                  setSearchInput("");
                  setSearchOpen(false);
                }}
              >
                <IconClose />
              </button>
            )}
          </div>

          {showQuickResults && (
            <div className="graph-search-results" role="listbox">
              {quickEntityHits.map((entity) => (
                <button
                  key={`qe-${entity.id}`}
                  type="button"
                  role="option"
                  aria-selected={
                    selected?.type === "entity" && selected.id === entity.id
                  }
                  className="graph-search-result"
                  onClick={() => {
                    focusNode({ type: "entity", id: entity.id });
                    setSearchOpen(false);
                  }}
                >
                  <span className="graph-search-result__tag">
                    {s.entityKindLabels[entity.kind as EntityKind] ?? entity.kind}
                  </span>
                  <span className="graph-search-result__name">{entity.name}</span>
                  <span className="graph-search-result__meta">
                    {entity.conversation_count}
                  </span>
                </button>
              ))}
              {quickCallHits.map((conv) => (
                <button
                  key={`qc-${conv.conversation_id}`}
                  type="button"
                  role="option"
                  aria-selected={
                    selected?.type === "conversation" &&
                    selected.id === conv.conversation_id
                  }
                  className="graph-search-result"
                  onClick={() => {
                    focusNode({ type: "conversation", id: conv.conversation_id });
                    setSearchOpen(false);
                  }}
                >
                  <span className="graph-search-result__tag">
                    {formatRecordingDateTime(conv.created_at_ms, lang)}
                  </span>
                  <span className="graph-search-result__name">{conv.title}</span>
                  <span className="graph-search-result__meta">
                    {formatMmSs(conv.duration_ms)}
                  </span>
                </button>
              ))}
            </div>
          )}
        </div>

        <div className="graph-filters" role="group" aria-label={s.allKinds}>
          <button
            type="button"
            className={`pill-btn pill-btn--sm${kindFilter === null ? " is-active" : ""}`}
            onClick={() => setKindFilter(null)}
          >
            {s.allKinds}
          </button>
          {ENTITY_KINDS.map((kind) => (
            <button
              key={kind}
              type="button"
              className={`pill-btn pill-btn--sm${kindFilter === kind ? " is-active" : ""}`}
              onClick={() =>
                setKindFilter((prev) => (prev === kind ? null : kind))
              }
            >
              <span>{s.entityKindLabels[kind]}</span>
            </button>
          ))}
          <button
            type="button"
            className={`pill-btn pill-btn--sm${hideUnanalyzed ? " is-active" : ""}`}
            aria-pressed={hideUnanalyzed}
            onClick={() => setHideUnanalyzed((prev) => !prev)}
          >
            <span>{s.hideUnanalyzed}</span>
          </button>
        </div>

        <span className="graph-stats">
          {s.statsSummary(
            graph.conversations.length,
            graph.entities.length,
            graph.links.length,
          )}
        </span>

        {batchProgress ? (
          <div className="graph-batch-pill" role="status">
            <span className="graph-batch-pill__text">
              {s.batchProgressText(
                batchProgress.completed,
                batchProgress.total,
                batchProgress.current_title,
              )}
            </span>
            {onCancelBatch && (
              <button
                type="button"
                className="pill-btn pill-btn--sm"
                onClick={onCancelBatch}
              >
                {s.batchCancelBtn}
              </button>
            )}
          </div>
        ) : (
          unanalyzedCount > 0 &&
          onBatchAnalyze && (
            <button
              type="button"
              className="pill-btn pill-btn--sm graph-batch-btn"
              onClick={() => (aiConfigured ? onBatchAnalyze() : onOpenSettings?.())}
            >
              <IconSparkles />
              <span>{s.batchAnalyzeBtn(unanalyzedCount)}</span>
            </button>
          )
        )}
      </header>

      {error && (
        <div className="graph-error" role="alert">
          {error}
        </div>
      )}

      {(selectedEntity || selectedConversation) && (
        <aside className="graph-inspector" aria-live="polite">
          {selectedEntity ? (
            <div className="graph-inspector__section">
              <div className="graph-inspector__kicker">
                <span>
                  {s.entityKindLabels[selectedEntity.kind as EntityKind] ??
                    selectedEntity.kind}
                </span>
                <span className="graph-badge">
                  {s.mentionsCount(entityChronicle.length)}
                </span>
                <button
                  type="button"
                  className="icon-btn icon-btn--xs"
                  aria-label={s.closeInspector}
                  onClick={() => setSelected(null)}
                >
                  <IconClose />
                </button>
              </div>
              <h2 className="graph-inspector__title">{selectedEntity.name}</h2>
              <p className="graph-inspector__label">{s.entityChronicleHeading}</p>

              <div className="graph-timeline">
                {entityChronicle.map((conv) => (
                  <article key={conv.conversation_id} className="graph-link-card">
                    <div className="graph-link-card__meta">
                      <span>{formatRecordingDateTime(conv.created_at_ms, lang)}</span>
                      <span>{formatMmSs(conv.duration_ms)}</span>
                    </div>
                    <h3 className="graph-link-card__title">{conv.title}</h3>
                    <p className="graph-link-card__copy">
                      {conv.summary ?? s.noSummaryYet}
                    </p>
                    <div className="graph-link-card__actions">
                      <button
                        type="button"
                        className="btn-link"
                        onClick={() => onOpenRecording(conv.conversation_id)}
                      >
                        {s.openRecording}
                      </button>
                    </div>
                  </article>
                ))}
              </div>
            </div>
          ) : selectedConversation ? (
            <div className="graph-inspector__section">
              <div className="graph-inspector__kicker">
                <span>{s.conversationHeading}</span>
                <span>
                  {formatRecordingDateTime(selectedConversation.created_at_ms, lang)}
                </span>
                <button
                  type="button"
                  className="icon-btn icon-btn--xs graph-inspector__close"
                  aria-label={s.closeInspector}
                  onClick={() => setSelected(null)}
                >
                  <IconClose />
                </button>
              </div>
              <h2 className="graph-inspector__title">
                {selectedConversation.title}
              </h2>
              <p className="graph-inspector__copy">
                {selectedConversation.summary ?? s.noSummaryYet}
              </p>

              <div className="graph-inspector__actions">
                <button
                  type="button"
                  className="btn-primary btn-sm"
                  onClick={() => onOpenRecording(selectedConversation.conversation_id)}
                >
                  {s.openRecording}
                </button>
                {!selectedConversation.has_analysis &&
                  (onAnalyzeRecording || onOpenSettings) && (
                    <button
                      type="button"
                      className={`btn btn--ghost btn--compact${
                        analyzingConversationId ===
                        selectedConversation.conversation_id
                          ? " is-spinning"
                          : ""
                      }`}
                      disabled={
                        analyzingConversationId ===
                        selectedConversation.conversation_id
                      }
                      onClick={() =>
                        aiConfigured && onAnalyzeRecording
                          ? onAnalyzeRecording(
                              selectedConversation.conversation_id,
                            )
                          : onOpenSettings?.()
                      }
                    >
                      <IconSparkles />
                      <span>
                        {analyzingConversationId ===
                        selectedConversation.conversation_id
                          ? s.analyzingFromGraph
                          : s.analyzeFromGraph}
                      </span>
                    </button>
                  )}
              </div>

              {selectedConversation.entity_ids.length > 0 && (
                <div className="graph-inspector__block">
                  <p className="graph-inspector__label">{s.entitiesInCallHeading}</p>
                  <div className="graph-pill-list">
                    {selectedConversation.entity_ids
                      .map((eid) => entityMap.get(eid))
                      .filter((item): item is GraphEntityNode => Boolean(item))
                      .map((entity) => (
                        <button
                          key={entity.id}
                          type="button"
                          className="entity-chip entity-chip--btn"
                          onClick={() =>
                            setSelected({ type: "entity", id: entity.id })
                          }
                        >
                          <span>{entity.name}</span>
                        </button>
                      ))}
                  </div>
                </div>
              )}

              {relatedLinksForConversation.length > 0 && (
                <div className="graph-inspector__block">
                  <p className="graph-inspector__label">{s.relatedCallsHeading}</p>
                  <div className="graph-timeline">
                    {relatedLinksForConversation.map(({ link, peer }, idx) => (
                      <article
                        key={`${peer.conversation_id}-${link.relation}-${idx}`}
                        className="graph-link-card"
                      >
                        <div className="graph-link-card__meta">
                          <span>
                            {link.relation === "shared_entity"
                              ? s.reasonSharedEntities
                              : s.reasonSemantic}
                          </span>
                          <span>
                            {formatRecordingDateTime(peer.created_at_ms, lang)}
                          </span>
                        </div>
                        <h3 className="graph-link-card__title">{peer.title}</h3>
                        <p className="graph-link-card__copy">{link.reason}</p>
                        <div className="graph-link-card__actions">
                          <button
                            type="button"
                            className="btn-link"
                            onClick={() =>
                              setSelected({
                                type: "conversation",
                                id: peer.conversation_id,
                              })
                            }
                          >
                            {peer.title}
                          </button>
                          <button
                            type="button"
                            className="btn-link"
                            onClick={() => onOpenRecording(peer.conversation_id)}
                          >
                            {s.openRecording}
                          </button>
                        </div>
                      </article>
                    ))}
                  </div>
                </div>
              )}
            </div>
          ) : null}
        </aside>
      )}

      <div className="graph-zoom">
        <button
          type="button"
          className="icon-btn icon-btn--sm"
          aria-label={s.zoomIn}
          title={s.zoomIn}
          onClick={() => {
            userMovedCameraRef.current = true;
            setZoom((z) => Math.min(2.6, z * 1.18));
          }}
        >
          +
        </button>
        <button
          type="button"
          className="icon-btn icon-btn--sm"
          aria-label={s.zoomOut}
          title={s.zoomOut}
          onClick={() => {
            userMovedCameraRef.current = true;
            setZoom((z) => Math.max(0.42, z / 1.18));
          }}
        >
          −
        </button>
        <button
          type="button"
          className="icon-btn icon-btn--sm"
          aria-label={s.resetView}
          title={s.resetView}
          onClick={() => {
            userMovedCameraRef.current = false;
            const wrap = wrapRef.current;
            const width = Math.max(1, wrap?.clientWidth ?? 800);
            const height = Math.max(1, wrap?.clientHeight ?? 600);
            const topClearance = Math.max(56, (hudRef.current?.offsetHeight ?? 56) + 12);
            const fit = computeFitTransform(layout.nodes, width, height, topClearance);
            setZoom(fit.zoom);
            setPan(fit.pan);
            setDraggedPositions({});
          }}
        >
          ⌖
        </button>
      </div>
    </section>
  );
}
