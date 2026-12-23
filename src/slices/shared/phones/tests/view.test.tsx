import { expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { ApiError } from "#api";
import { LocaleProvider } from "#locale";
import featureJson from "../feature.json?raw";
import { gesture, point, problem, validInput } from "../ui/web/client";
import { pictures } from "../ui/web/video";
import { copy } from "../ui/web/copy";
import { Draft } from "../ui/web/Draft";
import screenSrc from "../ui/web/PhoneScreen.tsx?raw";
import viewSrc from "../ui/web/view.tsx?raw";
import Phones from "../ui/web/view";

// The one way to see the Draft panel after its review without a browser: its states are seeded in order
// (text, photo, loading, failed, review). Off, `useState` is React's own.
const seed = vi.hoisted(() => ({ on: false, calls: 0 }));
vi.mock("react", async (importOriginal) => {
  const actual = await importOriginal<typeof import("react")>();
  const useState = ((initial: unknown) => {
    if (!seed.on) return actual.useState(initial);
    seed.calls += 1;
    return actual.useState(seed.calls === 2 ? "QUJD" : seed.calls === 5 ? true : initial);
  }) as typeof actual.useState;
  return { ...actual, useState };
});

test("no screenshot, command or task text renders before explicit selection, and a single Add phone action is in the header", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Phones draft="Unsent draft" />
      </LocaleProvider>,
    );
    expect(html).toContain(copy[language].title);
    expect(html.split(copy[language].addPhoneAction)).toHaveLength(2);
    expect(html).not.toMatch(/<img|Unsent draft|LinkedIn|textarea/);
  }
});
test("map touch positions into the real frame and clamp swipe duration", () => {
  const r = { left: 50, top: 100, width: 270, height: 600 };
  expect(point(r, 1080, 2400, 185, 400)).toEqual({ x: 540, y: 1200 });
  expect(point(r, 1080, 2400, 320, 400)).toBeUndefined();
  const a = { x: 10, y: 30 },
    b = { x: 10, y: 60 };
  expect(gesture(a, b, 2, 500)).toEqual({ kind: "tap", ...a });
  expect(gesture(a, b, 40, 3000)).toEqual({ kind: "swipe", ...a, toX: b.x, toY: b.y, ms: 3000 });
  expect(gesture(a, b, 40, 9000)).toEqual({ kind: "swipe", ...a, toX: b.x, toY: b.y, ms: 5000 });
  expect(validInput("Hello 100%")).toBe(true);
  expect(validInput("Hello\n")).toBe(false);
  expect(validInput("Привет 👋")).toBe(true);
});

test("maps timeout and transport errors, in the same words in every language, and says when paused", () => {
  expect(problem(new ApiError(504, "timeout"))).toBe("timeout");
  expect(problem(new ApiError(504, "gateway"))).toBe("timeout");
  expect(problem(new DOMException("timed out", "TimeoutError"))).toBe("timeout");
  expect(problem(new ApiError(503, "unavailable"))).toBe("unavailable");
  expect(problem(new ApiError(403, "denied"))).toBe("denied");

  const keys = Object.keys(copy.en).sort();
  for (const language of ["en", "ru", "pt-BR"] as const) {
    expect(Object.keys(copy[language]).sort()).toEqual(keys);
    const dict = copy[language];
    expect(Object.values(dict).join(" ")).not.toMatch(/LinkedIn|host\.docker\.internal|127\.0\.0\.1/);
    const pausedHtml = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Phones paused onBack={() => undefined} draft="Unsent draft" />
      </LocaleProvider>,
    );
    expect(pausedHtml).toContain(dict.paused);
    expect(pausedHtml).not.toMatch(/<img|Unsent draft|LinkedIn/);
  }
});

test("Draft disables review when text contains disallowed C0 or C1 control characters", () => {
  for (const sample of ["Hello\u0007World", "Hello\u0085World"]) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Draft initial={sample} send={async () => false} disabled={false} />
      </LocaleProvider>,
    );
    expect(html).toMatch(new RegExp(`<button[^>]*disabled[^>]*>${copy.en.review}</button>`));
  }
});

const draftHtml = (reviewed: boolean) => {
  seed.on = reviewed;
  seed.calls = 0;
  try {
    return renderToStaticMarkup(<Draft initial="A note" send={async () => false} disabled={false} />);
  } finally {
    seed.on = false;
  }
};
const buttonLabelled = (html: string, label: string) =>
  (html.match(/<button\b[\s\S]*?<\/button>/g) ?? []).find(
    (b) => b.replace(/<[^>]*>/g, "").trim() === label || b.includes(`aria-label="${label}"`),
  );

test("before the review the draft can be edited and cannot be sent", () => {
  const html = draftHtml(false);
  expect(html).not.toMatch(/<textarea[^>]*readonly/i);
  expect(buttonLabelled(html, copy.en.review)).toBeDefined();
  expect(buttonLabelled(html, copy.en.openDraft)).toBeUndefined();
  expect(buttonLabelled(html, copy.en.picture)).toBeDefined();
});

test("after the review the text is read-only, the photo cannot be changed and only now it can be sent", () => {
  const html = draftHtml(true);
  expect(html).toMatch(/<textarea[^>]*readonly/i);
  expect(html).toMatch(/<input[^>]*type="file"[^>]*disabled/);
  expect(buttonLabelled(html, copy.en.remove)).toBeUndefined();
  expect(buttonLabelled(html, copy.en.picture)).toBeUndefined();
  expect(buttonLabelled(html, copy.en.review)).toBeUndefined();
  expect(buttonLabelled(html, copy.en.edit)).toBeDefined();
  expect(buttonLabelled(html, copy.en.openDraft)).toBeDefined();
  expect(html).toContain(copy.en.shareHint);
});

test("the draft panel is offered only when the task gave a non-blank draft", () => {
  // The panel is on the screen of an opened phone, which a static render does not reach: pin its two conditions.
  expect(viewSrc).toContain("draft={draft?.trim() ? draft : undefined}");
  expect(screenSrc).toContain("{draft !== undefined && (");
  expect(viewSrc).toContain("open(device, !!draft?.trim(), ctrl.signal)");
});

// What the card of the slice says it does (F70), word for word and in order.
const f70 = [
  "В обычной Linux-системе и на macOS используется существующий локальный ADB, в Docker адрес выбирается по признаку контейнера. Нет публикации ADB вовне. Свой сервер ADB поднимается внутри контейнера только там, где у контейнера нет имени компьютера (Linux без Docker Desktop): телефон подключается по адресу и шести цифрам.",
  "Участник проекта видит только имеющиеся транспортные подключения ADB. Для управления нужно выбрать авторизованное USB или сопряжённое Wi-Fi устройство и отдельно открыть его экран.",
  "Каждый участник может нажимать и проводить по изображению, использовать «Назад», «Домой» и вводить короткий однострочный текст на любом языке. Переключение устройства, потеря связи и пауза прекращают управление.",
  "Снимки и видео экрана остаются в памяти. Открывая экран, программа проверяет сеанс, физический отпечаток и пользователя Android; нажатия идут сразу и по порядку, не дожидаясь картинки.",
  "Передача текста и локального фото через Android доступна только для черновика задачи после проверки участником. Автопубликации нет.",
  "Агент работает с телефоном командой из любой своей линии: список, take, release, снимок экрана, любая команда shell, apk. Держит телефон сам агент, сколько нужно; другому отвечают «busy, ИМЯ has it». Свободен только по release, «Остановить» человека или удалению агента; пауза команды не пропускает.",
];
test("feature.json carries every point of F70, word for word and in order", () => {
  const { acceptance } = JSON.parse(featureJson) as { acceptance: string[] };
  expect(acceptance).toEqual(f70);
});

test("the video is cut into whole pictures, whatever pieces it comes in", () => {
  const got: [number, boolean, string | undefined][] = [];
  const feed = pictures((data, key, codec) => got.push([data.length, key, codec]));
  const start = [0, 0, 0, 1];
  const sps = [...start, 0x67, 0x64, 0x00, 0x1f, 9];
  const pps = [...start, 0x68, 1];
  const whole = [...start, 0x65, 1, 2, 3];
  const next = [...start, 0x41, 4];
  const end = [...start, 9, 0x10];
  const stream = [...sps, ...pps, ...whole, ...next, ...end];
  for (const byte of stream) feed(Uint8Array.of(byte));
  // The parameters go with the picture after them; the delimiter ends the last one without waiting.
  expect(got).toEqual([
    [sps.length + pps.length + whole.length, true, "avc1.64001f"],
    [next.length, false, "avc1.64001f"],
  ]);
  feed(Uint8Array.of(...next, ...end));
  expect(got).toHaveLength(3);
});
