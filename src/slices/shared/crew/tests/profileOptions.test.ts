import { expect, test } from "vitest";
import catalog from "../contract/profile-catalog.json";
import { profileOptions } from "../ui/web";

// F06 P4: the areas of work the officer's plan may name (`area` of a task), handed to its prompt by the host like the
// skill library: the catalog id and its name in the language, never the officer's own coordination.
test("the plan's areas are the catalog profiles by id and name in every language, without the coordination", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const options = profileOptions(language);
    expect(options.map((o) => o.id)).toEqual(catalog.filter((p) => !p.officerOnly).map((p) => p.id));
    expect(options.map((o) => o.label)).toEqual(catalog.filter((p) => !p.officerOnly).map((p) => p[language][0]));
    expect(options.some((o) => o.id === "coordination")).toBe(false);
  }
});
