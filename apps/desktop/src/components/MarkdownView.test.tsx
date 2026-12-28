import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import {
  MarkdownView,
  countMarkdownTasks,
  extractMarkdownHeadings,
  toggleMarkdownTaskLine,
} from "./MarkdownView";

describe("MarkdownView", () => {
  afterEach(() => cleanup());

  it("renders standard, tab, and NBSP blockquotes without stalling", () => {
    const md = [
      "> Standard quote",
      ">\tTab quote",
      ">\u00a0NBSP quote",
      ">",
      "Paragraph after bare gt",
    ].join("\n");

    const { container } = render(<MarkdownView markdown={md} />);
    const quotes = container.querySelectorAll("blockquote");
    expect(quotes.length).toBeGreaterThanOrEqual(1);
    expect(quotes[0].textContent).toContain("Standard quote");
    expect(quotes[0].textContent).toContain("Tab quote");
    expect(quotes[0].textContent).toContain("NBSP quote");
    expect(container.textContent).toContain("Paragraph after bare gt");
  });

  it("invokes onJumpTimestamp when clicking an inline [MM:SS] badge or range", () => {
    const onJump = vi.fn();
    render(
      <MarkdownView
        markdown="Key decision made at [02:15] and discussed in [03:10–04:05]."
        onJumpTimestamp={onJump}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "02:15" }));
    expect(onJump).toHaveBeenCalledWith(135_000);

    fireEvent.click(screen.getByRole("button", { name: "03:10–04:05" }));
    expect(onJump).toHaveBeenCalledWith(190_000);
  });

  it("renders GFM tables including short separators, alignment, inline formatting, and timestamps", () => {
    const onJump = vi.fn();
    const md = [
      "## Что спрашивали и как я ответил",
      "| Вопрос | Суть ответа | Оценка | Таймкод |",
      "|--|:--:|--:|---|",
      "| **Стек?** | `Python`, *FastAPI* и `a\\|b` | Убедительно | [02:13]–[02:14] |",
      "| CRM? | ~~Нет~~ Не участвовал | Слабо | [06:51] |",
    ].join("\n");

    const { container } = render(
      <MarkdownView markdown={md} onJumpTimestamp={onJump} />,
    );

    const table = container.querySelector("table.md-table");
    expect(table).not.toBeNull();
    const headers = Array.from(table!.querySelectorAll("thead th")).map(
      (th) => th.textContent,
    );
    expect(headers).toEqual(["Вопрос", "Суть ответа", "Оценка", "Таймкод"]);

    const rows = table!.querySelectorAll("tbody tr");
    expect(rows.length).toBe(2);
    expect(rows[0].querySelector("strong")?.textContent).toBe("Стек?");
    expect(rows[0].querySelector("em")?.textContent).toBe("FastAPI");
    expect(rows[0].textContent).toContain("a|b");
    expect(rows[1].querySelector("del")?.textContent).toBe("Нет");

    const headerCells = table!.querySelectorAll("thead th");
    expect((headerCells[1] as HTMLElement).style.textAlign).toBe("center");
    expect((headerCells[2] as HTMLElement).style.textAlign).toBe("right");

    fireEvent.click(screen.getByRole("button", { name: "02:13" }));
    expect(onJump).toHaveBeenCalledWith(133_000);
  });

  it("toggles interactive task checkboxes, attaches timestamp previews, and extracts section outline headings", () => {
    const md = [
      "## Итог",
      "Договорились созвониться [01:05].",
      "## Задачи",
      "- [ ] Отправить follow-up",
      "- [x] Проверить логи",
      "## Риски",
      "Нет явных рисков.",
    ].join("\n");

    expect(countMarkdownTasks(md)).toEqual({ done: 1, total: 2 });
    const headings = extractMarkdownHeadings(md, "sec");
    expect(headings.map((h) => h.text)).toEqual(["Итог", "Задачи", "Риски"]);

    const onToggle = vi.fn();
    render(
      <MarkdownView
        markdown={md}
        sectionIdPrefix="sec"
        onJumpTimestamp={() => {}}
        getTimestampPreview={(ms) => `[01:05] You: quote at ${ms}`}
        onToggleTask={onToggle}
      />,
    );

    expect(screen.getByRole("button", { name: "01:05" })).toHaveAttribute(
      "title",
      "[01:05] You: quote at 65000",
    );

    const checkboxes = screen.getAllByRole("checkbox");
    expect(checkboxes).toHaveLength(2);
    expect(checkboxes[0]).toHaveAttribute("aria-checked", "false");
    expect(checkboxes[1]).toHaveAttribute("aria-checked", "true");

    fireEvent.click(checkboxes[0]);
    expect(onToggle).toHaveBeenCalledWith(3, true);

    const toggled = toggleMarkdownTaskLine(md, 3, true);
    expect(toggled).toContain("- [x] Отправить follow-up");
    expect(countMarkdownTasks(toggled)).toEqual({ done: 2, total: 2 });
  });
});
