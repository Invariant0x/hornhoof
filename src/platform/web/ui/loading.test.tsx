import { describe, expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { Loading } from "#controls";
import { LocaleProvider, type Language } from "#locale";

const render = (node: React.ReactNode, language: Language = "en") =>
  renderToStaticMarkup(<LocaleProvider initial={language}>{node}</LocaleProvider>);

describe("Loading", () => {
  test("waiting is a quiet status line with the place's own text", () => {
    const html = render(<Loading text="Reading the list" error={false} onRetry={() => {}} />);
    expect(html).toMatch(/^<p [^>]*role="status"[^>]*>Reading the list<\/p>$/);
  });

  test("failure is an alert, and only a place that can try again has the button, in every language", () => {
    const words = { en: "Try again", ru: "Повторить", "pt-BR": "Tentar de novo" } as const;
    for (const [language, word] of Object.entries(words)) {
      const html = render(<Loading text="Reading" error="It did not come" onRetry={() => {}} />, language as Language);
      expect(html).toMatch(/role="alert"[^>]*>It did not come</);
      expect(html).toMatch(new RegExp(`<button[^>]*>${word}</button>`));
      expect(html).not.toContain("Reading");
    }
    expect(render(<Loading text="Reading" error="It did not come" />)).not.toContain("<button");
  });
});
