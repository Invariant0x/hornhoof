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
  const press = { down: vi.fn(), move: vi.fn(), up: vi.fn(), interrupt: vi.fn(), click: vi.fn(), cancel: vi.fn(), retry: vi.fn() };
  const view = { locked: state.kind === "recording", hint: false, busy: false };
  const html = renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <VoiceControls state={state} seconds={3} view={view} press={press} {...over} />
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
  expect(r.deps.createUrl).not.toHaveBeenCalled();
});

test("R3: a locked recording has a button to cancel it and an arrow to send it; Cancel only cancels", () => {
  const { press: calls } = show({ kind: "recording", since: 0 });
  expect(buttonLabels(), "no Cancel button while recording").toContain(String(words("en")["cancelRecording"]));
  press(String(words("en")["cancelRecording"]));
  expect(buttonLabels()).toContain(mediaCopy.en.send);
  expect(calls.cancel).toHaveBeenCalledTimes(1);
  expect(calls.click).not.toHaveBeenCalled();
});

test("a recording held by the finger shows the time and how to cancel, and the arrow is not there yet", () => {
  const { html } = show({ kind: "recording", since: 0 }, { view: { locked: false, hint: false, busy: false } }, "ru");
  expect(html).toContain("Запись 0:03");
  expect(html).toContain("‹ Влево — отмена");
  expect(buttonLabels()).toContain("Записать голосовое");
});

test("a short press leaves the words to hold", () => {
  const { html } = show({ kind: "idle" }, { view: { locked: false, hint: true, busy: false } }, "ru");
  expect(html).toContain("Удерживайте, чтобы записать");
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
  press(mediaCopy.en.discard);
  expect(calls.cancel).toHaveBeenCalledTimes(1);
  expect(calls.click).not.toHaveBeenCalled();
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
