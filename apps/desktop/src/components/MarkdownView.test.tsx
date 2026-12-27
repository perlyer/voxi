import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { MarkdownView } from "./MarkdownView";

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

  it("invokes onJumpTimestamp when clicking an inline [MM:SS] badge", () => {
    const onJump = vi.fn();
    render(
      <MarkdownView
        markdown="Key decision made at [02:15] during review."
        onJumpTimestamp={onJump}
      />,
    );

    const btn = screen.getByRole("button", { name: "02:15" });
    fireEvent.click(btn);
    expect(onJump).toHaveBeenCalledWith(135_000);
  });
});
