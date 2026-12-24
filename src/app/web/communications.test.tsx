import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { LocaleProvider } from "#locale";
import { WorldlessNav } from "./shell";
import type { Panel } from "./panel";
import { words } from "./words";

describe("C1: the messenger section is the Communications centre", () => {
  it("names the section in all three languages", () => {
    expect(words.ru.chat).toBe("Центр связи");
    expect(words.en.chat).toBe("Communications");
    expect(words["pt-BR"].chat).toBe("Comunicações");
  });

  it("keeps the chat key: the chat page is the one shown as the comms centre", () => {
    const key: Panel = "chat";
    const html = renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <WorldlessNav page={key} go={() => undefined} labels={{ chat: words.ru.chat, tasks: words.ru.tasks, crew: words.ru.crew, settings: words.ru.settings }} />
      </LocaleProvider>,
    );
    expect(html).toContain('aria-current="page">Центр связи</button>');
    expect(html).not.toContain(">Чат<");
  });
});
