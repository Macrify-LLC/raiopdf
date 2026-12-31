// @vitest-environment jsdom
import { afterEach, describe, expect, it } from "vitest";
import { isUpdaterRuntime } from "./appUpdates";

const originalUserAgent = navigator.userAgent;

function setRuntime(tauri: boolean, userAgent: string): void {
  if (tauri) {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
  } else {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  }
  Object.defineProperty(window.navigator, "userAgent", { value: userAgent, configurable: true });
}

afterEach(() => {
  setRuntime(false, originalUserAgent);
});

describe("isUpdaterRuntime", () => {
  it("checks for updates in the Windows and macOS desktop apps", () => {
    setRuntime(true, "Mozilla/5.0 (Windows NT 10.0; Win64; x64)");
    expect(isUpdaterRuntime()).toBe(true);
    setRuntime(true, "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)");
    expect(isUpdaterRuntime()).toBe(true);
  });

  it("never checks the upstream release feed from the Linux build", () => {
    setRuntime(true, "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko)");
    expect(isUpdaterRuntime()).toBe(false);
  });

  it("stays off in a plain browser", () => {
    setRuntime(false, "Mozilla/5.0 (X11; Linux x86_64)");
    expect(isUpdaterRuntime()).toBe(false);
  });
});
