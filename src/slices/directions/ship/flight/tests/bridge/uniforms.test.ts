import { afterEach, expect, test, vi } from "vitest";
import { uniformUpdates } from "../../ui/web/bridge/uniforms";
import hornhoof from "../../ui/web/bridge/hornhoof.png?url";

const logo = "/assets/mark.svg", aliases = new Map([["human readable", "hh.alias"]]);
afterEach(() => vi.unstubAllGlobals());

test("one local image serves each active wearer, including physical aliases", async () => {
  vi.stubGlobal("location", new URL("http://localhost/"));
  const send = vi.fn(), rgba = new Uint8Array([1, 3, 4, 255]);
  const decode = vi.fn(async () => rgba);
  const update = uniformUpdates(send, decode);
  const cast = { "human readable": { providerMark: logo }, sam: { providerMark: logo }, other: { name: "Other" } };
  await update(cast, aliases);
  await update({ ...cast }, aliases);
  expect(decode.mock.calls).toEqual([[logo], [hornhoof]]);
  expect(send.mock.calls).toEqual([[[
    { people: ["hh.alias", "sam"], rgba }, { people: ["other"], rgba }, { people: [], rgba, chest: true },
  ]]]);
  await update({}, aliases);
  expect(send).toHaveBeenLastCalledWith([]);
});

test("a change of subscription revokes the old icon and ignores late work", async () => {
  vi.stubGlobal("location", new URL("http://localhost/"));
  const send = vi.fn();
  let finish!: (pixels: Uint8Array) => void;
  const slow = new Promise<Uint8Array>((resolve) => { finish = resolve; });
  const replace = new Uint8Array([4, 5, 6, 255]);
  const update = uniformUpdates(send, (src) => src === logo ? slow : Promise.resolve(replace));
  const old = update({ sam: { providerMark: logo } }, aliases);
  await update({ sam: { providerMark: "/assets/other.svg" } }, aliases);
  finish(new Uint8Array());
  await old;
  expect(send.mock.calls).toEqual([[[]], [[{ people: ["sam"], rgba: replace }, { people: [], rgba: replace, chest: true }]]]);
});

test("without a subscription the back carries the Hornhoof mark", async () => {
  vi.stubGlobal("location", new URL("http://localhost/"));
  const send = vi.fn(), rgba = new Uint8Array([7, 7, 7, 255]), decode = vi.fn(async () => rgba);
  const update = uniformUpdates(send, decode);
  await update({ sam: { providerMark: logo } }, aliases);
  await update({ sam: {} }, aliases);
  expect(decode).toHaveBeenLastCalledWith(hornhoof);
  expect(send).toHaveBeenLastCalledWith([{ people: ["sam"], rgba }, { people: [], rgba, chest: true }]);
});

test("external URLs, markup and unavailable images are never loaded", async () => {
  vi.stubGlobal("location", new URL("http://localhost/"));
  const send = vi.fn(), decode = vi.fn(async () => { throw Error("missing image"); });
  await uniformUpdates(send, decode)({
    a: { providerMark: "//outside.invalid/mark.svg" },
    b: { providerMark: "data:text/html,unknown" },
    c: { providerMark: "/api/accounts" },
    d: { providerMark: logo },
  }, aliases);
  expect(decode.mock.calls).toEqual([[hornhoof], [logo]]);
  expect(send).toHaveBeenLastCalledWith([]);
});
