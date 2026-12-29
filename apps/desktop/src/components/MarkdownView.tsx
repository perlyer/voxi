import { Fragment, type CSSProperties, type ReactNode } from "react";

interface MarkdownViewProps {
  markdown: string;
  onJumpTimestamp?: (ms: number) => void;
  getTimestampPreview?: (ms: number) => string | undefined;
  onToggleTask?: (lineIndex: number, nextChecked: boolean) => void;
  sectionIdPrefix?: string;
}

export interface MarkdownHeading {
  id: string;
  text: string;
  level: number;
}

type CellAlign = "left" | "center" | "right";

const INLINE_TOKEN_RE =
  /(\[\d{1,2}:\d{2}(?::\d{2})?(?:\s*[–—-]\s*\d{1,2}:\d{2}(?::\d{2})?)?\]|\*\*[^*\n]+\*\*|~~[^~\n]+~~|`[^`\n]+`|\*(?!\s)[^*\n]+?(?<!\s)\*)/g;

const TASK_LINE_RE = /^(\s*[-*+]\s+)\[([ xX])\](\s+.*)$/;

function stripInlineSyntax(raw: string): string {
  return raw
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/~~([^~]+)~~/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\*([^*]+)\*/g, "$1")
    .trim();
}

export function extractMarkdownHeadings(
  markdown: string,
  sectionIdPrefix = "md-sec",
): MarkdownHeading[] {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  const headings: MarkdownHeading[] = [];
  let inCode = false;
  let idx = 0;
  for (const rawLine of lines) {
    const trimmed = rawLine.trim();
    if (trimmed.startsWith("```")) {
      inCode = !inCode;
      continue;
    }
    if (inCode) continue;
    const match = /^(#{1,6})\s+(.+)$/.exec(trimmed);
    if (match) {
      const level = match[1].length;
      const text = stripInlineSyntax(match[2]);
      if (text) {
        headings.push({
          id: `${sectionIdPrefix}-${idx++}`,
          text,
          level,
        });
      }
    }
  }
  return headings;
}

export function countMarkdownTasks(markdown: string): {
  done: number;
  total: number;
} {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  let inCode = false;
  let done = 0;
  let total = 0;
  for (const line of lines) {
    const trimmed = line.trim();
    if (trimmed.startsWith("```")) {
      inCode = !inCode;
      continue;
    }
    if (inCode) continue;
    const match = TASK_LINE_RE.exec(line);
    if (match) {
      total++;
      if (match[2].toLowerCase() === "x") {
        done++;
      }
    }
  }
  return { done, total };
}

export function toggleMarkdownTaskLine(
  markdown: string,
  lineIndex: number,
  nextChecked: boolean,
): string {
  const usesCrlf = markdown.includes("\r\n");
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  if (lineIndex < 0 || lineIndex >= lines.length) {
    return markdown;
  }
  const match = TASK_LINE_RE.exec(lines[lineIndex]);
  if (!match) {
    return markdown;
  }
  lines[lineIndex] = `${match[1]}[${nextChecked ? "x" : " "}]${match[3]}`;
  return lines.join(usesCrlf ? "\r\n" : "\n");
}

function parseTimestampMs(token: string): number | null {
  const inner = token.slice(1, -1).split(/[–—-]/)[0]?.trim() ?? "";
  const parts = inner.split(":").map((p) => Number.parseInt(p, 10));
  if (parts.some((n) => Number.isNaN(n))) return null;
  if (parts.length === 2) {
    return (parts[0] * 60 + parts[1]) * 1000;
  }
  if (parts.length === 3) {
    return (parts[0] * 3600 + parts[1] * 60 + parts[2]) * 1000;
  }
  return null;
}

function renderInline(
  text: string,
  onJumpTimestamp?: (ms: number) => void,
  getTimestampPreview?: (ms: number) => string | undefined,
): ReactNode[] {
  const parts: ReactNode[] = [];
  let lastIndex = 0;
  let key = 0;
  for (const match of text.matchAll(INLINE_TOKEN_RE)) {
    const idx = match.index ?? 0;
    if (idx > lastIndex) {
      parts.push(text.slice(lastIndex, idx));
    }
    const token = match[0];
    if (token.startsWith("[") && token.endsWith("]")) {
      const ms = parseTimestampMs(token);
      const preview = ms !== null ? getTimestampPreview?.(ms) : undefined;
      if (ms !== null && onJumpTimestamp) {
        parts.push(
          <button
            key={key++}
            type="button"
            className="md-ts-chip"
            title={preview}
            onClick={() => onJumpTimestamp(ms)}
          >
            {token.slice(1, -1)}
          </button>,
        );
      } else {
        parts.push(
          <span
            key={key++}
            className="md-ts-chip md-ts-chip--static"
            title={preview}
          >
            {token.slice(1, -1)}
          </span>,
        );
      }
    } else if (token.startsWith("**") && token.endsWith("**")) {
      parts.push(
        <strong key={key++}>
          {renderInline(token.slice(2, -2), onJumpTimestamp, getTimestampPreview)}
        </strong>,
      );
    } else if (token.startsWith("~~") && token.endsWith("~~")) {
      parts.push(
        <del key={key++} className="md-del">
          {renderInline(token.slice(2, -2), onJumpTimestamp, getTimestampPreview)}
        </del>,
      );
    } else if (token.startsWith("`") && token.endsWith("`")) {
      parts.push(
        <code key={key++} className="md-inline-code">
          {token.slice(1, -1)}
        </code>,
      );
    } else if (token.startsWith("*") && token.endsWith("*")) {
      parts.push(
        <em key={key++}>
          {renderInline(token.slice(1, -1), onJumpTimestamp, getTimestampPreview)}
        </em>,
      );
    } else {
      parts.push(token);
    }
    lastIndex = idx + token.length;
  }
  if (lastIndex < text.length) {
    parts.push(text.slice(lastIndex));
  }
  return parts;
}

function splitTableRow(rawLine: string): string[] {
  const trimmed = rawLine.trim();
  const cells: string[] = [];
  let current = "";
  let inCode = false;

  for (let idx = 0; idx < trimmed.length; idx++) {
    const ch = trimmed[idx];
    if (ch === "\\" && idx + 1 < trimmed.length && trimmed[idx + 1] === "|") {
      current += "|";
      idx++;
      continue;
    }
    if (ch === "`") {
      inCode = !inCode;
      current += ch;
      continue;
    }
    if (ch === "|" && !inCode) {
      cells.push(current.trim());
      current = "";
      continue;
    }
    current += ch;
  }
  cells.push(current.trim());

  if (trimmed.startsWith("|") && cells.length > 0 && cells[0] === "") {
    cells.shift();
  }
  if (
    trimmed.endsWith("|") &&
    !trimmed.endsWith("\\|") &&
    cells.length > 0 &&
    cells[cells.length - 1] === ""
  ) {
    cells.pop();
  }
  return cells;
}

function parseTableSeparator(line: string): CellAlign[] | null {
  const trimmed = line.trim();
  if (!trimmed.includes("|") && !/^:?-{1,}:?$/.test(trimmed)) {
    return null;
  }
  const cells = splitTableRow(trimmed);
  if (cells.length === 0) return null;
  const aligns: CellAlign[] = [];
  for (const cell of cells) {
    const compact = cell.replace(/\s+/g, "");
    if (!/^:?-{1,}:?$/.test(compact)) {
      return null;
    }
    const left = compact.startsWith(":");
    const right = compact.endsWith(":");
    if (left && right) {
      aligns.push("center");
    } else if (right) {
      aligns.push("right");
    } else {
      aligns.push("left");
    }
  }
  return aligns;
}

function isTableStart(lines: readonly string[], index: number): boolean {
  if (index + 1 >= lines.length) return false;
  const headerLine = lines[index].trim();
  if (!headerLine || !headerLine.includes("|")) return false;
  if (/^(#{1,6}\s+|```|>\s*)/.test(headerLine)) return false;
  const aligns = parseTableSeparator(lines[index + 1]);
  if (!aligns) return false;
  const headerCells = splitTableRow(headerLine);
  return headerCells.length > 0 && aligns.length > 0;
}

function alignCellStyle(align?: CellAlign): CSSProperties | undefined {
  if (!align || align === "left") return undefined;
  return { textAlign: align };
}

function isBlockStarter(lines: readonly string[], index: number): boolean {
  const trimmed = lines[index].trim();
  if (!trimmed) return true;
  if (/^(#{1,6}\s+|[-*+]\s+|\d+\.\s+|>(?:\s|$)|```|[-*_]{3,}$)/.test(trimmed)) {
    return true;
  }
  return isTableStart(lines, index);
}

export function MarkdownView({
  markdown,
  onJumpTimestamp,
  getTimestampPreview,
  onToggleTask,
  sectionIdPrefix = "md-sec",
}: MarkdownViewProps) {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  const blocks: ReactNode[] = [];
  let i = 0;
  let blockKey = 0;
  let headingIdx = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();
    if (!trimmed) {
      i++;
      continue;
    }

    if (trimmed.startsWith("```")) {
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !lines[i].trim().startsWith("```")) {
        codeLines.push(lines[i]);
        i++;
      }
      if (i < lines.length) i++;
      blocks.push(
        <pre key={blockKey++} className="md-code-block">
          <code>{codeLines.join("\n")}</code>
        </pre>,
      );
      continue;
    }

    const headingMatch = /^(#{1,6})\s+(.+)$/.exec(trimmed);
    if (headingMatch) {
      const level = headingMatch[1].length;
      const content = renderInline(
        headingMatch[2],
        onJumpTimestamp,
        getTimestampPreview,
      );
      const secId = stripInlineSyntax(headingMatch[2])
        ? `${sectionIdPrefix}-${headingIdx++}`
        : undefined;
      if (level === 1) {
        blocks.push(
          <h2 key={blockKey++} id={secId} className="md-h1">
            {content}
          </h2>,
        );
      } else if (level === 2) {
        blocks.push(
          <h3 key={blockKey++} id={secId} className="md-h2">
            {content}
          </h3>,
        );
      } else {
        blocks.push(
          <h4 key={blockKey++} id={secId} className="md-h3">
            {content}
          </h4>,
        );
      }
      i++;
      continue;
    }

    if (/^[-*_]{3,}$/.test(trimmed)) {
      blocks.push(<hr key={blockKey++} className="md-hr" />);
      i++;
      continue;
    }

    if (isTableStart(lines, i)) {
      const headerCells = splitTableRow(lines[i]);
      const aligns = parseTableSeparator(lines[i + 1]) ?? [];
      i += 2;
      const bodyRows: string[][] = [];
      while (i < lines.length) {
        const rowTrimmed = lines[i].trim();
        if (
          !rowTrimmed ||
          !rowTrimmed.includes("|") ||
          /^(#{1,6}\s+|```|>(?:\s|$)|[-*_]{3,}$)/.test(rowTrimmed)
        ) {
          break;
        }
        bodyRows.push(splitTableRow(lines[i]));
        i++;
      }
      const colCount = Math.max(
        headerCells.length,
        aligns.length,
        ...bodyRows.map((r) => r.length),
      );
      blocks.push(
        <div key={blockKey++} className="md-table-wrap">
          <table className="md-table">
            <thead>
              <tr>
                {Array.from({ length: colCount }, (_, colIdx) => (
                  <th key={colIdx} style={alignCellStyle(aligns[colIdx])}>
                    {renderInline(
                      headerCells[colIdx] ?? "",
                      onJumpTimestamp,
                      getTimestampPreview,
                    )}
                  </th>
                ))}
              </tr>
            </thead>
            {bodyRows.length > 0 && (
              <tbody>
                {bodyRows.map((row, rowIdx) => (
                  <tr key={rowIdx}>
                    {Array.from({ length: colCount }, (_, colIdx) => (
                      <td key={colIdx} style={alignCellStyle(aligns[colIdx])}>
                        {renderInline(
                          row[colIdx] ?? "",
                          onJumpTimestamp,
                          getTimestampPreview,
                        )}
                      </td>
                    ))}
                  </tr>
                ))}
              </tbody>
            )}
          </table>
        </div>,
      );
      continue;
    }

    if (/^>(?:\s|$)/.test(trimmed)) {
      const quoteLines: string[] = [];
      while (i < lines.length && /^>(?:\s|$)/.test(lines[i].trim())) {
        const stripped = lines[i].trim().replace(/^>\s?/, "");
        if (stripped.length > 0) {
          quoteLines.push(stripped);
        }
        i++;
      }
      if (quoteLines.length > 0) {
        blocks.push(
          <blockquote key={blockKey++} className="md-quote">
            {quoteLines.map((ql, idx) => (
              <p key={idx}>
                {renderInline(ql, onJumpTimestamp, getTimestampPreview)}
              </p>
            ))}
          </blockquote>,
        );
      }
      continue;
    }

    if (/^[-*+]\s+/.test(trimmed)) {
      const items: {
        checked: boolean | null;
        text: string;
        indent: number;
        lineIndex: number;
      }[] = [];
      while (i < lines.length && /^[-*+]\s+/.test(lines[i].trim())) {
        const lineIndex = i;
        const leadingSpaces = lines[i].match(/^(\s*)/)?.[1].length ?? 0;
        const indent = Math.min(3, Math.floor(leadingSpaces / 2));
        const rawItem = lines[i].trim().replace(/^[-*+]\s+/, "");
        const taskMatch = /^\[([ xX])\]\s+(.+)$/.exec(rawItem);
        if (taskMatch) {
          items.push({
            checked: taskMatch[1].toLowerCase() === "x",
            text: taskMatch[2],
            indent,
            lineIndex,
          });
        } else {
          items.push({ checked: null, text: rawItem, indent, lineIndex });
        }
        i++;
      }
      const hasTasks = items.some((it) => it.checked !== null);
      blocks.push(
        <ul key={blockKey++} className={hasTasks ? "md-list md-list--tasks" : "md-list"}>
          {items.map((it, idx) => (
            <li
              key={idx}
              className={
                it.checked !== null
                  ? `md-task-item${it.checked ? " is-done" : ""}`
                  : undefined
              }
              style={it.indent > 0 ? { marginLeft: `${it.indent * 16}px` } : undefined}
            >
              {it.checked !== null &&
                (onToggleTask ? (
                  <button
                    type="button"
                    role="checkbox"
                    aria-checked={it.checked}
                    aria-label={it.text}
                    className={`md-task-box md-task-box--interactive${
                      it.checked ? " is-checked" : ""
                    }`}
                    onClick={() => onToggleTask(it.lineIndex, !it.checked)}
                  >
                    {it.checked ? "✓" : ""}
                  </button>
                ) : (
                  <span
                    className={`md-task-box${it.checked ? " is-checked" : ""}`}
                    aria-hidden="true"
                  >
                    {it.checked ? "✓" : ""}
                  </span>
                ))}
              <span className={it.checked ? "md-task-text is-done" : "md-task-text"}>
                {renderInline(it.text, onJumpTimestamp, getTimestampPreview)}
              </span>
            </li>
          ))}
        </ul>,
      );
      continue;
    }

    if (/^\d+\.\s+/.test(trimmed)) {
      const items: { text: string; indent: number }[] = [];
      while (i < lines.length && /^\d+\.\s+/.test(lines[i].trim())) {
        const leadingSpaces = lines[i].match(/^(\s*)/)?.[1].length ?? 0;
        const indent = Math.min(3, Math.floor(leadingSpaces / 2));
        items.push({ text: lines[i].trim().replace(/^\d+\.\s+/, ""), indent });
        i++;
      }
      blocks.push(
        <ol key={blockKey++} className="md-list md-list--ordered">
          {items.map((item, idx) => (
            <li
              key={idx}
              style={item.indent > 0 ? { marginLeft: `${item.indent * 16}px` } : undefined}
            >
              {renderInline(item.text, onJumpTimestamp, getTimestampPreview)}
            </li>
          ))}
        </ol>,
      );
      continue;
    }

    const paraLines: string[] = [];
    while (i < lines.length && !isBlockStarter(lines, i)) {
      paraLines.push(lines[i].trim());
      i++;
    }
    if (paraLines.length === 0) {
      paraLines.push(trimmed);
      i++;
    }
    blocks.push(
      <p key={blockKey++} className="md-p">
        {paraLines.map((pl, idx) => (
          <Fragment key={idx}>
            {idx > 0 && <br />}
            {renderInline(pl, onJumpTimestamp, getTimestampPreview)}
          </Fragment>
        ))}
      </p>,
    );
  }

  return <div className="md-view">{blocks}</div>;
}
