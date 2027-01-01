import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { alone, Files, hear } from "./Files";

const shown = (...files: [string, string][]) =>
  renderToStaticMarkup(<Files files={files.map(([name, type]) => ({ id: name, name, type, size: 9 }))} url={(id) => "/f/" + id} />);

it("a voice message has no file name, another sound names itself, neither has the browser's controls", () => {
  const voice = shown(["voice-1.webm", "audio/webm"]);
  expect(voice).not.toContain(">voice-1.webm<");
  expect(voice).not.toContain("controls");
  expect(voice).toContain('role="slider"');
  expect(shown(["briefing.mp3", "audio/mpeg"])).toContain(">briefing.mp3<");
});

it("a picture opens over the page and not in a new tab; a video waits behind our button", () => {
  const picture = shown(["a.png", "image/png"]);
  expect(picture).toContain('<button type="button"');
  expect(picture).not.toContain("_blank");
  const video = shown(["v.webm", "video/webm"]);
  expect(video).not.toContain("controls");
  expect(video).toContain("<button");
});

it("only one sound plays at a time", () => {
  const player = () => ({ pause: vi.fn() }) as unknown as HTMLMediaElement;
  const first = player();
  const second = player();
  alone({ currentTarget: first });
  alone({ currentTarget: second });
  expect(first.pause).toHaveBeenCalled();
  expect(second.pause).not.toHaveBeenCalled();
});

it("the words of a recording come though the server did not answer once while it was hearing it", async () => {
  vi.useFakeTimers();
  const answer = (body: unknown) => new Response(JSON.stringify(body));
  const ask = vi.fn()
    .mockResolvedValueOnce(answer({ hearing: true }))
    .mockRejectedValueOnce(new TypeError("no network"))
    .mockResolvedValueOnce(new Response("", { status: 502 }))
    .mockResolvedValueOnce(answer({ text: "Hello" }));
  vi.stubGlobal("fetch", ask);
  const show = vi.fn();
  hear("/words", show);
  await vi.advanceTimersByTimeAsync(20_000);
  expect(show.mock.calls).toEqual([["Hello"]]);
  expect(ask).toHaveBeenCalledTimes(4);
  vi.unstubAllGlobals();
  vi.useRealTimers();
});
