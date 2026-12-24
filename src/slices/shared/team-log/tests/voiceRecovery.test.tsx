// F08 · the voice message. R3: cancelling a recording sends no file. R4: a microphone that cannot be used says
// how to get it back, and a press of Try again asks once more.
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, test, vi } from "vitest";
import { LocaleProvider, type Language } from "#locale";
import { VoiceControls } from "../ui/web/VoiceReply";
import type { VoiceState } from "../ui/web/voice";
import { mediaCopy } from "../ui/web/mediaCopy";
import { ChatStore } from "../ui/web/workChatState";
import { buttonLabels, forgetButtons, press } from "./clickable";
import { voiceRig } from "./voiceRig";

const { rig } = voiceRig(vi.fn);
vi.mock("#controls", async (original) => (await import("./clickable")).withClickable(await original<typeof import("#controls")>()));
afterEach(forgetButtons);

type Controls = Parameters<typeof VoiceControls>[0];
const words = (language: Language) => mediaCopy[language] as unknown as Record<string, unknown>;
const sentence = (language: Language, code: string) => mediaCopy[language].voice(code);

function show(state: VoiceState, over: Partial<Controls> = {}, language: Language = "en") {
  const press = { down: vi.fn(), up: vi.fn(), interrupt: vi.fn(), cancel: vi.fn(), retry: vi.fn() };
  const html = renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <VoiceControls state={state} seconds={3} view={{ busy: false }} press={press} {...over} />
    </LocaleProvider>,
  );
  return { html, press };
}

test("R3: a recording under way can be cancelled: the microphone is freed and no file is made", async () => {
  const r = rig();
  await r.voice.start();
  expect(r.voice.state().kind).toBe("recording");
  r.voice.discard();
  expect(r.track.stop).toHaveBeenCalled();
  expect(r.recorder.stop).toHaveBeenCalledTimes(1);
  expect(r.voice.state().kind).toBe("idle");
  expect(r.voice.take(), "a cancelled recording became a file").toBeUndefined();
});

test("R3: a recording under way has the bin, the time, the wave, the send button and the way out", () => {
  const { html, press: calls } = show({ kind: "recording", since: 0 }, {}, "ru");
  expect(html).toContain(">0:03</small>");
  expect(html).toContain("<canvas");
  expect(html).toContain(mediaCopy.ru.slide);
  expect(buttonLabels()).toContain(mediaCopy.ru.send);
  press(mediaCopy.ru.cancelRecording);
  expect(calls.cancel).toHaveBeenCalledTimes(1);
  expect(calls.up).not.toHaveBeenCalled();
});

test("while sending is closed a recording under way can be ended, and a finished one waits", () => {
  const send = `aria-label="${mediaCopy.en.send}"`;
  const button = (state: VoiceState) => show(state, { disabled: true }).html.split("<button").find((b) => b.includes(send));
  expect(button({ kind: "recording", since: 0 })).not.toContain("disabled");
  expect(button({ kind: "recorded", file: new File(["x"], "a.webm"), seconds: 3 })).toContain("disabled");
});

test("a screen reader's lone click sends a kept recording and starts none", () => {
  const kept = show({ kind: "recorded", file: new File(["x"], "a.webm"), seconds: 3 });
  press(mediaCopy.en.send);
  expect(kept.press.down).toHaveBeenCalledTimes(1);
  expect(kept.press.up).toHaveBeenCalledTimes(1);
  forgetButtons();
  const idle = show({ kind: "idle" });
  press(mediaCopy.en.record);
  expect(idle.press.down).not.toHaveBeenCalled();
});

test("at rest there is the microphone alone", () => {
  const { html } = show({ kind: "idle" });
  expect(buttonLabels()).toEqual([mediaCopy.en.record]);
  expect(html).not.toContain("<canvas");
});

test("R3: a recording that is thrown away sends no file, and the text goes without one", async () => {
  const upload = vi.fn();
  const send = vi.fn(async () => []);
  const store = new ChatStore({
    load: async () => [],
    send,
    paused: () => false,
    media: () => ({ upload, remove: vi.fn(), url: () => "", maxBytes: 1 << 20 }),
  });
  store.open("direct:mira");
  await new Promise((resolve) => setTimeout(resolve, 0));
  const r = rig();
  await r.voice.start();
  r.voice.stop();
  expect(r.voice.state().kind).toBe("recorded");
  const { press: calls } = show(r.voice.state());
  press(mediaCopy.en.cancelRecording);
  expect(calls.cancel).toHaveBeenCalledTimes(1);
  expect(calls.up).not.toHaveBeenCalled();
  r.voice.discard();
  expect(r.voice.state().kind).toBe("idle");
  store.draft("direct:mira", "No voice, just text");
  expect(await store.send("direct:mira")).toBe(true);
  expect(upload).not.toHaveBeenCalled();
  expect(send).toHaveBeenCalledWith("direct:mira", "No voice, just text", [], expect.any(String), expect.any(Function));
});

test("R4: a refused microphone says it in a few words, in every language", () => {
  expect(sentence("ru", "denied")).toBe("Нет доступа к микрофону");
  expect(sentence("en", "denied")).toBe("No microphone access");
  expect(sentence("pt-BR", "denied")).toBe("Sem acesso ao microfone");
});

test("R4: no microphone and an old browser each have their own advice", () => {
  const microphone = { en: /connect|plug/i, ru: /подключ/i, "pt-BR": /conecte/i };
  const browser = { en: /another browser|different browser/i, ru: /друг[а-я]* браузер/i, "pt-BR": /outro navegador/i };
  for (const language of ["en", "ru", "pt-BR"] as const) {
    expect(sentence(language, "no_microphone"), language + ": no advice for a missing microphone").toMatch(microphone[language]);
    expect(sentence(language, "unsupported"), language + ": no advice for a browser without a recorder").toMatch(browser[language]);
    expect(new Set(["denied", "no_microphone", "unsupported"].map((code) => sentence(language, code))).size).toBe(3);
  }
});

test("R4: Try again is offered after a refusal and asks for the microphone again only when pressed", () => {
  const retry = words("ru")["retry"];
  expect(retry, "no Try again text").toBe("Повторить");
  for (const language of ["en", "pt-BR"] as const) expect(words(language)["retry"], language).toEqual(expect.any(String));
  const { html, press: calls } = show({ kind: "error", code: "denied" }, {}, "ru");
  expect(html).toContain(sentence("ru", "denied"));
  expect(html).toContain(">Повторить</button>");
  expect(calls.retry, "the microphone was asked for before any press").not.toHaveBeenCalled();
  press("Повторить");
  expect(calls.retry).toHaveBeenCalledTimes(1);
});

test("R4: a browser that cannot record gets no Try again", () => {
  show({ kind: "error", code: "unsupported" });
  expect(buttonLabels()).not.toContain(String(words("en")["retry"]));
  expect(buttonLabels()).toContain(mediaCopy.en.record);
});
