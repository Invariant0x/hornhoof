import { describe, expect, it } from "vitest";
import { pageTitle, showTitle } from "./title";
import previewSrc from "./preview.tsx?raw";
import indexHtml from "./index.html?raw";

describe("the page title follows the ship the user named (F02/F65)", () => {
  it("without a name it is Hornhoof; with a name it is «<ship> · Hornhoof»", () => {
    expect(pageTitle("")).toBe("Hornhoof");
    expect(pageTitle("   ")).toBe("Hornhoof");
    expect(pageTitle("Ласточка")).toBe("Ласточка · Hornhoof");
  });

  it("a change of the name changes the title of the page", () => {
    const page = { title: "Hornhoof" };
    showTitle(page, "Ласточка");
    expect(page.title).toBe("Ласточка · Hornhoof");
    showTitle(page, "Nova");
    expect(page.title).toBe("Nova · Hornhoof");
    showTitle(page, "");
    expect(page.title).toBe("Hornhoof");
  });

  it("the page starts neutral and the shell sets the title from the ship's name whenever it changes", () => {
    expect(indexHtml).toContain("<title>Hornhoof</title>");
    expect(indexHtml).not.toMatch(/Keel|Киль/);
    expect(previewSrc).toMatch(/useEffect\(\(\) => showTitle\(document, settings\.name\), \[settings\.name\]\)/);
  });
});
