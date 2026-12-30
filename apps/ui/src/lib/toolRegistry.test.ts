import { describe, expect, it } from "vitest";
import { ORGANIZE_TOOLS, organizeToolsForPlatform } from "./toolRegistry";

describe("organizeToolsForPlatform", () => {
  it("keeps every Organize tool on Windows, macOS and the web", () => {
    expect(organizeToolsForPlatform("windows")).toEqual(ORGANIZE_TOOLS);
    expect(organizeToolsForPlatform("macos")).toEqual(ORGANIZE_TOOLS);
    expect(organizeToolsForPlatform("web")).toEqual(ORGANIZE_TOOLS);
  });

  it("leaves PDF -> Word out on Linux, where Microsoft Word cannot run", () => {
    const ids = organizeToolsForPlatform("linux").map((tool) => tool.id);
    expect(ids).not.toContain("pdf-to-word");
    expect(ids).toHaveLength(ORGANIZE_TOOLS.length - 1);
  });
});
