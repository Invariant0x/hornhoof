import { describe, expect, it } from "vitest";
import { profileOptions } from "../../slices/shared/crew/ui/web";
import previewSrc from "./preview.tsx?raw";

// F06 P4: the officer's plan may name a task's area of work; the host gives the mission the crew's areas in the
// language of the screen.
describe("P4 host: the mission's areas of work", () => {
  it("are the crew's profiles in each language, with ids and labels", () => {
    for (const language of ["en", "ru", "pt-BR"] as const) {
      const areas = profileOptions(language);
      expect(areas.length).toBeGreaterThan(0);
      for (const area of areas) expect(area).toEqual({ id: expect.any(String), label: expect.any(String) });
    }
  });

  it("the host passes them to useMission, remade only when the language changes", () => {
    expect(previewSrc).toContain(
      "const mission = useMission(directory, skillLibrary, useMemo(() => profileOptions(language), [language]), repositoryConnected);",
    );
  });
});
