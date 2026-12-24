import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { tr } from "../ui/web/labels";
import { adjacent, source, settings, station } from "../ui/web/radio";
import Sound, { isCompactSlot } from "../ui/web/view";

class FakeAudio extends EventTarget {
  src = "";
  error: unknown = null;
  readyState = 0;
  seeking = false;
  currentTime = 0;
  duration = 100;
  volume = 1;
  play = vi.fn(() => Promise.resolve());
  pause = vi.fn();
  load = vi.fn();
  removeAttribute = vi.fn((name: string) => {
    if (name === "src") this.src = "";
  });
}

class FakeWindow extends EventTarget {
  setTimeout = (...args: Parameters<typeof setTimeout>) => globalThis.setTimeout(...args);
  clearTimeout = (id?: Parameters<typeof clearTimeout>[0]) => globalThis.clearTimeout(id);
  setInterval = (...args: Parameters<typeof setInterval>) => globalThis.setInterval(...args);
  clearInterval = (id?: Parameters<typeof clearInterval>[0]) => globalThis.clearInterval(id);
}

function fakeStorage() {
  const data = new Map<string, string>();
  return {
    getItem: vi.fn((key: string) => (data.has(key) ? (data.get(key) as string) : null)),
    setItem: vi.fn((key: string, value: string) => {
      data.set(key, String(value));
    }),
    removeItem: vi.fn((key: string) => {
      data.delete(key);
    }),
    clear: vi.fn(() => data.clear()),
  };
}

test("the station loops in both directions and resolves offline tracks next to the HTML", () => {
  expect(adjacent(18, 1)).toBe(0);
  expect(adjacent(0, -1)).toBe(18);
  expect(source(0, "file:")).toBe("./space/syncwave/radio-01.mp3");
  const list = Array.from({ length: 19 }, (_, i) => source(i, "http:"));
  expect(new Set(list).size).toBe(19);
  for (const [i, url] of list.entries()) {
    expect(url).toMatch(/^\//);
    expect(new URL(url, "http://localhost").pathname).toMatch(new RegExp(`/space/syncwave/radio-${String(i + 1).padStart(2, "0")}\\.mp3$`));
  }
  expect(() => source(19, "http:")).toThrow(/Missing radio track/);
});

test("restores a listening position and independent levels without restoring playback", () => {
  const saved = { index: 9, position: 13.6, music: 0, engines: 83 };
  expect(settings({ ...saved, playing: true })).toEqual(saved);
  expect(settings({ index: 19, position: -9, music: null, engines: 101 })).toEqual(settings());
});

test("a hidden page keeps the radio playing; only a world pause stops it and resume continues", () => {
  vi.useFakeTimers();
  const fakeWindow = new FakeWindow();
  const fakeDocument = new EventTarget();
  Object.defineProperty(fakeDocument, "hidden", { configurable: true, writable: true, value: false });
  vi.stubGlobal("window", fakeWindow);
  vi.stubGlobal("document", fakeDocument);
  vi.stubGlobal("location", { protocol: "http:" });
  vi.stubGlobal("localStorage", fakeStorage());
  vi.stubGlobal("EventTarget", EventTarget);
  vi.stubGlobal("Audio", FakeAudio);

  let radio: ReturnType<typeof station> | undefined;
  try {
    const audio = new FakeAudio();
    let last: { playing: boolean; failed: boolean } | undefined;
    radio = station(audio as unknown as HTMLAudioElement, settings(), (state) => {
      last = state;
    });

    radio.toggle();
    expect(audio.src).toBe(source(0, "http:"));
    expect(audio.play).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(500);

    (fakeDocument as unknown as { hidden: boolean }).hidden = true;
    fakeDocument.dispatchEvent(new Event("visibilitychange"));
    vi.advanceTimersByTime(500);
    expect(last?.playing).toBe(true);
    expect(last?.failed).toBe(false);
    expect(audio.pause).not.toHaveBeenCalled();

    radio.pauseWorld(true);
    expect(audio.pause).toHaveBeenCalledTimes(1);
    expect(audio.volume).toBe(0);
    radio.pauseWorld(false);
    expect(audio.play).toHaveBeenCalledTimes(2);
    expect(last?.playing).toBe(true);
  } finally {
    radio?.dispose();
    vi.useRealTimers();
    vi.unstubAllGlobals();
  }
});

test("compact mode triggers for narrow viewports (<=699px) or narrow slots (<=154px) while desktop stays split", () => {
  expect(isCompactSlot(true, 176, false)).toBe(true);
  expect(isCompactSlot(false, 154, false)).toBe(true);
  expect(isCompactSlot(false, 128, false)).toBe(true);
  expect(isCompactSlot(false, 98, false)).toBe(true);
  expect(isCompactSlot(false, 174, true)).toBe(true);
  expect(isCompactSlot(false, 174, false)).toBe(false);
  expect(isCompactSlot(false, 155, false)).toBe(false);
});

test("renders localized single-word Radio trigger without SyncWave/SingWave in any locale", () => {
  const active = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Sound />
    </LocaleProvider>,
  );
  const paused = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Sound paused />
    </LocaleProvider>,
  );
  const ru = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <Sound />
    </LocaleProvider>,
  );
  const pt = renderToStaticMarkup(
    <LocaleProvider initial="pt-BR">
      <Sound />
    </LocaleProvider>,
  );

  expect(active.match(/>Radio<\/span>/g)).toHaveLength(1);
  expect(active).toContain('data-playing="false"');
  expect(active).toContain('data-settings-open="false"');
  expect(active).toContain('aria-label="Radio settings"');
  expect(active).toContain('aria-label="Turn on radio"');
  expect(active).toContain('aria-pressed="false">Play</button>');
  expect(paused).toMatch(/disabled=""[^>]*aria-pressed="false"[^>]*>Play<\/button>/);

  expect(ru.match(/>Радио<\/span>/g)).toHaveLength(1);
  expect(ru).toContain('aria-label="Настройки радио"');
  expect(ru).toContain('aria-label="Включить радио"');
  expect(ru).toContain("Радио · 01 / 19");

  expect(pt.match(/>Rádio<\/span>/g)).toHaveLength(1);
  expect(pt).toContain('aria-label="Configurações do rádio"');
  expect(pt).toContain('aria-label="Ligar rádio"');
  expect(pt).toContain("Rádio · 01 / 19");

  for (const html of [active, paused, ru, pt]) {
    expect(html.toLowerCase()).not.toContain("syncwave");
    expect(html.toLowerCase()).not.toContain("singwave");
  }

  expect(tr("Играть", "ru")).toBe("Играть");
  expect(tr("Остановить", "ru")).toBe("Остановить");
  expect(tr("Играть", "en")).toBe("Play");
  expect(tr("Остановить", "en")).toBe("Pause");
  expect(tr("Играть", "pt-BR")).toBe("Tocar");
  expect(tr("Остановить", "pt-BR")).toBe("Pausar");
});
