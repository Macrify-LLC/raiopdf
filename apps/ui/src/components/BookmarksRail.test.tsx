// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PdfOutlineItem, PdfOutlineState } from "@raiopdf/engine-api";
import { BookmarksRail, scrollRowIntoList } from "./BookmarksRail";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

// Fake layout: the bookmark list is LIST_HEIGHT px tall and each root row is
// ROW_HEIGHT px, stacked in order and offset by the list's scrollTop.
const LIST_HEIGHT = 200;
const ROW_HEIGHT = 40;

describe("BookmarksRail scrolling", () => {
  let root: Root | null = null;
  let host: HTMLDivElement | null = null;
  const originalGetBoundingClientRect = HTMLElement.prototype.getBoundingClientRect;
  const originalScrollIntoView = HTMLElement.prototype.scrollIntoView;
  const originalWindowScrollTo = window.scrollTo;
  const scrollIntoView = vi.fn();
  const windowScrollTo = vi.fn();

  beforeEach(() => {
    HTMLElement.prototype.getBoundingClientRect = function getBoundingClientRect() {
      return fakeRect(this);
    };
    scrollIntoView.mockClear();
    windowScrollTo.mockClear();
    HTMLElement.prototype.scrollIntoView = scrollIntoView;
    window.scrollTo = windowScrollTo as unknown as typeof window.scrollTo;
  });

  afterEach(() => {
    if (root) {
      act(() => root?.unmount());
    }
    host?.remove();
    root = null;
    host = null;
    HTMLElement.prototype.getBoundingClientRect = originalGetBoundingClientRect;
    HTMLElement.prototype.scrollIntoView = originalScrollIntoView;
    window.scrollTo = originalWindowScrollTo;
  });

  it("keeps the toolbar outside the list that scrolls", () => {
    const container = renderRail(outlineWith(10));
    const list = getList(container);

    expect(list.querySelector(".bookmarks-rail__tree")).not.toBeNull();
    expect(list.querySelector(".bookmarks-rail__toolbar")).toBeNull();
    expect(container.querySelector(".bookmarks-rail__toolbar")).not.toBeNull();
    expect(list.contains(getButton(container, "Add bookmark"))).toBe(false);
  });

  it("scrolls only the bookmark list to a newly added bookmark", async () => {
    const onChange = vi.fn();
    const container = renderRail(outlineWith(10), { onChange });
    const list = getList(container);
    expect(list.scrollTop).toBe(0);

    await click(getButton(container, "Add bookmark"));

    expect(onChange).toHaveBeenCalledOnce();
    // The engine re-reads the outline after a write and hands back new ids,
    // so the new row is found by position: the 11th root row.
    const newRow = list.querySelector<HTMLElement>('[data-bookmark-path="10"]');
    expect(newRow?.textContent).toContain("Bookmark 3");
    // Row 10 spans 400-440px; the list shows 0-200px, so it scrolls by 240px.
    expect(list.scrollTop).toBe(10 * ROW_HEIGHT + ROW_HEIGHT - LIST_HEIGHT);
    expect(scrollIntoView).not.toHaveBeenCalled();
    expect(windowScrollTo).not.toHaveBeenCalled();
  });

  it("leaves the list where it is when the new bookmark is already in view", async () => {
    const container = renderRail(outlineWith(2));
    const list = getList(container);

    await click(getButton(container, "Add bookmark"));

    expect(list.querySelector('[data-bookmark-path="2"]')).not.toBeNull();
    expect(list.scrollTop).toBe(0);
  });

  it("does not scroll when the bookmark change is rejected", async () => {
    const container = renderRail(outlineWith(10), { accept: false });
    const list = getList(container);

    await click(getButton(container, "Add bookmark"));

    expect(list.querySelector('[data-bookmark-path="10"]')).toBeNull();
    expect(list.scrollTop).toBe(0);
  });

  function renderRail(
    initial: PdfOutlineState,
    { onChange = vi.fn(), accept = true }: { onChange?: (outline: PdfOutlineState) => void; accept?: boolean } = {},
  ): HTMLElement {
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);

    function Harness() {
      const [outline, setOutline] = useState(initial);
      return (
        <BookmarksRail
          outline={outline}
          outlineStatus={null}
          pageCount={12}
          currentPage={3}
          onStatusDismiss={vi.fn()}
          onNavigate={vi.fn()}
          onChange={async (next) => {
            onChange(next);
            if (accept) {
              setOutline(withEngineIds(next));
            }
            return accept;
          }}
        />
      );
    }

    act(() => {
      root?.render(<Harness />);
    });

    return host;
  }
});

describe("scrollRowIntoList", () => {
  it("scrolls up to a row above the visible part of the list", () => {
    const list = fakeScroller({ top: 100, bottom: 300 }, 120);
    const row = fakeBox({ top: 60, bottom: 90 });

    scrollRowIntoList(list, row);

    expect(list.scrollTop).toBe(80);
  });

  it("scrolls down just far enough to show a row below the list", () => {
    const list = fakeScroller({ top: 100, bottom: 300 }, 0);
    const row = fakeBox({ top: 290, bottom: 330 });

    scrollRowIntoList(list, row);

    expect(list.scrollTop).toBe(30);
  });

  it("leaves a fully visible row alone", () => {
    const list = fakeScroller({ top: 100, bottom: 300 }, 50);
    const row = fakeBox({ top: 150, bottom: 190 });

    scrollRowIntoList(list, row);

    expect(list.scrollTop).toBe(50);
  });

  it("scrolls right to a deeply nested row's first control", () => {
    const list = fakeScroller({ top: 100, bottom: 300, left: 0, right: 200 }, 50);
    const row = fakeRow({ top: 150, bottom: 190, left: 0, right: 420 }, { top: 150, bottom: 174, left: 260, right: 278 });

    scrollRowIntoList(list, row);

    expect(list.scrollTop).toBe(50);
    expect(list.scrollLeft).toBe(260);
  });

  it("scrolls back left to a shallow row after the list was scrolled sideways", () => {
    const list = fakeScroller({ top: 100, bottom: 300, left: 0, right: 200 }, 50, 260);
    const row = fakeRow({ top: 150, bottom: 190, left: -260, right: 0 }, { top: 150, bottom: 174, left: -247, right: -229 });

    scrollRowIntoList(list, row);

    expect(list.scrollLeft).toBe(13);
  });

  it("leaves the sideways scroll alone when the row's first control is in view", () => {
    const list = fakeScroller({ top: 100, bottom: 300, left: 0, right: 200 }, 50, 40);
    const row = fakeRow({ top: 150, bottom: 190, left: -40, right: 200 }, { top: 150, bottom: 174, left: 25, right: 43 });

    scrollRowIntoList(list, row);

    expect(list.scrollLeft).toBe(40);
  });
});

describe("bookmark panel layout CSS", () => {
  const css = (name: string) => readFileSync(`${process.cwd()}/src/components/${name}`, "utf8");

  it("scrolls the bookmark list inside a rail that cannot outgrow the panel", () => {
    const rail = ruleBody(css("BookmarksRail.css"), ".bookmarks-rail");
    const list = ruleBody(css("BookmarksRail.css"), ".bookmarks-rail__list");

    expect(rail).toMatch(/min-height:\s*0/);
    expect(rail).toMatch(/overflow:\s*hidden/);
    expect(list).toMatch(/min-height:\s*0/);
    expect(list).toMatch(/overflow-y:\s*auto/);
    expect(list).toMatch(/overscroll-behavior:\s*contain/);
  });

  it("lets deeply nested rows scroll sideways instead of clipping their controls", () => {
    const list = ruleBody(css("BookmarksRail.css"), ".bookmarks-rail__list");
    const row = ruleBody(css("BookmarksRail.css"), ".bookmarks-rail__row");

    expect(list).toMatch(/overflow-x:\s*auto/);
    expect(list).not.toMatch(/overflow-x:\s*hidden/);
    expect(row).toMatch(/min-width:\s*calc\(var\(--bookmark-depth\)\s*\*\s*13px\s*\+\s*\d+px\)/);
  });

  it("bounds the navigation panel body and the app body to the window", () => {
    const navBody = ruleBody(css("DocumentNavPanel.css"), ".document-nav-panel__body");
    const appBody = ruleBody(css("AppShell.css"), ".app-shell__body");
    const shell = ruleBody(css("AppShell.css"), ".app-shell");

    expect(navBody).toMatch(/min-height:\s*0/);
    expect(navBody).toMatch(/overflow:\s*hidden/);
    expect(appBody).toMatch(/grid-template-rows:\s*minmax\(0,\s*1fr\)/);
    expect(appBody).toMatch(/min-height:\s*0/);
    expect(shell).toMatch(/height:\s*100vh/);
    expect(shell).toMatch(/overflow:\s*(hidden|clip)/);
  });
});

function outlineWith(count: number): PdfOutlineState {
  return {
    openMode: "default",
    revision: "test",
    items: Array.from({ length: count }, (_, index): PdfOutlineItem => ({
      id: `ref:${index + 1}:0`,
      title: `Existing ${index + 1}`,
      target: { kind: "page", pageIndex: index % 12 },
    })),
  };
}

/** Mimics the engine re-reading the outline: same order, fresh ids. */
function withEngineIds(outline: PdfOutlineState): PdfOutlineState {
  let next = 100;
  const reId = (items: readonly PdfOutlineItem[]): PdfOutlineItem[] => items.map((item) => {
    const { children, ...rest } = item;
    const id = `ref:${next++}:0`;
    return children ? { ...rest, id, children: reId(children) } : { ...rest, id };
  });

  return { ...outline, items: reId(outline.items) };
}

function fakeRect(element: HTMLElement): DOMRect {
  if (element.classList.contains("bookmarks-rail__list")) {
    return rect(0, LIST_HEIGHT);
  }

  const path = element.dataset.bookmarkPath;
  const list = element.closest<HTMLElement>(".bookmarks-rail__list");
  if (path !== undefined && list && !path.includes(".")) {
    const top = Number(path) * ROW_HEIGHT - list.scrollTop;
    return rect(top, top + ROW_HEIGHT);
  }

  return rect(0, 0);
}

function rect(top: number, bottom: number, left = 0, right = 200): DOMRect {
  return {
    left,
    top,
    width: right - left,
    height: bottom - top,
    right,
    bottom,
    x: left,
    y: top,
    toJSON: () => ({}),
  } as DOMRect;
}

type Box = { top: number; bottom: number; left?: number; right?: number };

function fakeBox({ top, bottom, left, right }: Box): HTMLElement {
  const element = document.createElement("div");
  element.getBoundingClientRect = () => rect(top, bottom, left, right);
  return element;
}

function fakeScroller(box: Box, scrollTop: number, scrollLeft = 0): HTMLElement {
  const element = fakeBox(box);
  element.scrollTop = scrollTop;
  element.scrollLeft = scrollLeft;
  return element;
}

/** A row whose first control sits at `start`, as a nested row's twisty does. */
function fakeRow(box: Box, start: Box): HTMLElement {
  const row = fakeBox(box);
  row.append(fakeBox(start));
  return row;
}

/** The declarations of the first rule whose selector is exactly `selector`. */
function ruleBody(css: string, selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = new RegExp(`(?:^|\\n)${escaped}\\s*\\{([^}]*)\\}`).exec(css);
  if (!match?.[1]) {
    throw new Error(`No CSS rule for ${selector}.`);
  }
  return match[1];
}

function getList(container: HTMLElement): HTMLElement {
  const list = container.querySelector<HTMLElement>(".bookmarks-rail__list");
  if (!list) {
    throw new Error("Bookmark list was not rendered.");
  }
  return list;
}

async function click(button: HTMLButtonElement): Promise<void> {
  await act(async () => {
    button.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
}

function getButton(container: HTMLElement, name: string): HTMLButtonElement {
  const button = [...container.querySelectorAll("button")].find((candidate) =>
    candidate.textContent?.trim() === name || candidate.getAttribute("aria-label") === name);

  if (!(button instanceof HTMLButtonElement)) {
    throw new Error(`Button "${name}" was not rendered.`);
  }

  return button;
}
