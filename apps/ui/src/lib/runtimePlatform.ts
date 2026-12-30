export type RuntimePlatform = "web" | "macos" | "windows" | "linux";

export function detectRuntimePlatform(input: {
  tauri: boolean;
  userAgent: string;
}): RuntimePlatform {
  if (!input.tauri) {
    return "web";
  }

  if (/Macintosh|Mac OS X/i.test(input.userAgent)) {
    return "macos";
  }
  // WebKitGTK reports "X11; Linux x86_64" (also under Wayland). Windows'
  // WebView2 never does, so the Windows composition stays the default.
  if (/Linux|X11/i.test(input.userAgent) && !/Windows NT/i.test(input.userAgent)) {
    return "linux";
  }
  return "windows";
}

export function runtimePlatform(): RuntimePlatform {
  return detectRuntimePlatform({
    tauri: typeof window !== "undefined" && "__TAURI_INTERNALS__" in window,
    userAgent: typeof navigator === "undefined" ? "" : navigator.userAgent,
  });
}
