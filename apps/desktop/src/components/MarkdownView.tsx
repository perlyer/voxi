import { Fragment, type ReactNode } from "react";

interface MarkdownViewProps {
  markdown: string;
  onJumpTimestamp?: (ms: number) => void;
}

const TIMESTAMP_OR_INLINE_RE =
  /(\[\d{1,2}:\d{2}(?::\d{2})?\]|\*\*[^*]+\*\*|`[^`]+`)/g;

function parseTimestampMs(token: string): number | null {
  const inner = token.slice(1, -1);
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
): ReactNode[] {
  const parts: ReactNode[] = [];
  let lastIndex = 0;
  let key = 0;
  for (const match of text.matchAll(TIMESTAMP_OR_INLINE_RE)) {
    const idx = match.index ?? 0;
    if (idx > lastIndex) {
      parts.push(text.slice(lastIndex, idx));
    }
    const token = match[0];
    if (token.startsWith("[") && token.endsWith("]")) {
      const ms = parseTimestampMs(token);
      if (ms !== null && onJumpTimestamp) {
        parts.push(
          <button
            key={key++}
            type="button"
            className="md-ts-chip"
            onClick={() => onJumpTimestamp(ms)}
          >
            {token.slice(1, -1)}
          </button>,
        );
      } else {
        parts.push(
          <span key={key++} className="md-ts-chip md-ts-chip--static">
            {token.slice(1, -1)}
          </span>,
        );
      }
    } else if (token.startsWith("**") && token.endsWith("**")) {
      parts.push(<strong key={key++}>{token.slice(2, -2)}</strong>);
    } else if (token.startsWith("`") && token.endsWith("`")) {
      parts.push(
        <code key={key++} className="md-inline-code">
          {token.slice(1, -1)}
        </code>,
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

export function MarkdownView({ markdown, onJumpTimestamp }: MarkdownViewProps) {
  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  const blocks: ReactNode[] = [];
  let i = 0;
  let blockKey = 0;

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

    const headingMatch = /^(#{1,4})\s+(.+)$/.exec(trimmed);
    if (headingMatch) {
      const level = headingMatch[1].length;
      const content = renderInline(headingMatch[2], onJumpTimestamp);
      if (level === 1) {
        blocks.push(
          <h2 key={blockKey++} className="md-h1">
            {content}
          </h2>,
        );
      } else if (level === 2) {
        blocks.push(
          <h3 key={blockKey++} className="md-h2">
            {content}
          </h3>,
        );
      } else {
        blocks.push(
          <h4 key={blockKey++} className="md-h3">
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

    if (/^>\s+/.test(trimmed)) {
      const quoteLines: string[] = [];
      while (i < lines.length && /^>\s+/.test(lines[i].trim())) {
        quoteLines.push(lines[i].trim().replace(/^>\s+/, ""));
        i++;
      }
      blocks.push(
        <blockquote key={blockKey++} className="md-quote">
          {quoteLines.map((ql, idx) => (
            <p key={idx}>{renderInline(ql, onJumpTimestamp)}</p>
          ))}
        </blockquote>,
      );
      continue;
    }

    if (/^[-*+]\s+/.test(trimmed)) {
      const items: { checked: boolean | null; text: string }[] = [];
      while (i < lines.length && /^[-*+]\s+/.test(lines[i].trim())) {
        const rawItem = lines[i].trim().replace(/^[-*+]\s+/, "");
        const taskMatch = /^\[([ xX])\]\s+(.+)$/.exec(rawItem);
        if (taskMatch) {
          items.push({
            checked: taskMatch[1].toLowerCase() === "x",
            text: taskMatch[2],
          });
        } else {
          items.push({ checked: null, text: rawItem });
        }
        i++;
      }
      const hasTasks = items.some((it) => it.checked !== null);
      blocks.push(
        <ul key={blockKey++} className={hasTasks ? "md-list md-list--tasks" : "md-list"}>
          {items.map((it, idx) => (
            <li key={idx} className={it.checked !== null ? "md-task-item" : undefined}>
              {it.checked !== null && (
                <span
                  className={`md-task-box${it.checked ? " is-checked" : ""}`}
                  aria-hidden="true"
                >
                  {it.checked ? "✓" : ""}
                </span>
              )}
              <span>{renderInline(it.text, onJumpTimestamp)}</span>
            </li>
          ))}
        </ul>,
      );
      continue;
    }

    if (/^\d+\.\s+/.test(trimmed)) {
      const items: string[] = [];
      while (i < lines.length && /^\d+\.\s+/.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(/^\d+\.\s+/, ""));
        i++;
      }
      blocks.push(
        <ol key={blockKey++} className="md-list md-list--ordered">
          {items.map((text, idx) => (
            <li key={idx}>{renderInline(text, onJumpTimestamp)}</li>
          ))}
        </ol>,
      );
      continue;
    }

    const paraLines: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() !== "" &&
      !/^(#{1,4}\s+|[-*+]\s+|\d+\.\s+|>\s+|```|[-*_]{3,}$)/.test(lines[i].trim())
    ) {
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
            {renderInline(pl, onJumpTimestamp)}
          </Fragment>
        ))}
      </p>,
    );
  }

  return <div className="md-view">{blocks}</div>;
}
