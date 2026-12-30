import { describe, expect, it } from "vitest";
import { detectRuntimePlatform } from "./runtimePlatform";

describe("detectRuntimePlatform", () => {
  it("keeps ordinary browsers on the web composition", () => {
    expect(detectRuntimePlatform({ tauri: false, userAgent: "Macintosh" })).toBe("web");
    expect(detectRuntimePlatform({ tauri: false, userAgent: "X11; Linux x86_64" })).toBe("web");
  });

  it("detects the packaged macOS WKWebView", () => {
    expect(detectRuntimePlatform({
      tauri: true,
      userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)",
    })).toBe("macos");
  });

  it("uses the custom desktop composition for Windows Tauri windows", () => {
    expect(detectRuntimePlatform({
      tauri: true,
      userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
    })).toBe("windows");
  });

  it("detects the packaged Linux WebKitGTK webview", () => {
    expect(detectRuntimePlatform({
      tauri: true,
      userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko)",
    })).toBe("linux");
  });
});
