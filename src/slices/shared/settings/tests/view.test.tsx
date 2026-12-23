import { expect, test } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import View, { LimitsEditor } from "../ui/web/view";
import { LocaleProvider } from "#locale";
import { copy } from "../ui/web/labels";
import { defaults, normalise, GiB, initialLimits, installCommand, saveResult } from "../ui/web/model";

test("only the local owner sees Docker, members retain language and motion", () => {
  const member = renderToStaticMarkup(<View hosted participant />);
  expect(member).not.toContain("Docker");
  expect(member).toContain("English");
  expect(member).toContain("Star motion");
  expect(member).not.toContain("About");
  expect(renderToStaticMarkup(<View hosted />)).toContain("Docker");
  expect(renderToStaticMarkup(<View />)).not.toContain("Docker");
});

test("old saved limits are dropped when loading browser preferences", () => {
  const old = { ...defaults, name: " Маяк ", cpu: 17, memory: 17, disk: 4 };
  expect(normalise(old)).toEqual({ name: "Маяк", motion: true });
  expect(normalise({ ...defaults, name: "-#" })).toBeUndefined();
});

test("unknown and fractional limits never become an implicit installer choice", () => {
  const state = {
    instance: "my-ship",
    machine: null,
    cpuPercent: null,
    ramPercent: 87,
    quotaBytes: 23 * GiB + 1,
  };
  const values = initialLimits(state);
  expect(values).toEqual({ cpu: "", memory: "87", disk: "" });
  expect(installCommand(state.instance, values)).toBeUndefined();
  expect(initialLimits({ ...state, quotaBytes: 23 * GiB }).disk).toBe("23");
});

test("only validated installation names and whole limits can enter the command", () => {
  const values = { cpu: "10", memory: "100", disk: "4096" };
  expect(installCommand("my-ship", values)).toBe(
    "HORNHOOF_INSTANCE=my-ship sh ~/Downloads/hornhoof-keel.sh install 10 100 4096",
  );
  for (const id of [null, "a--b", "test-", "-test", "3ship", "bad;env", "a\n", "$(id)", "a".repeat(33)])
    expect(installCommand(id, values)).toBeUndefined();
  for (const patch of [
    { cpu: "9" },
    { memory: "101" },
    { disk: "4097" },
    { disk: "0" },
    { disk: "1.5" },
    { disk: "1e2" },
    { cpu: "20\n" },
  ])
    expect(installCommand("keel", { ...values, ...patch })).toBeUndefined();
});

test("a save is reported only after the host confirms it; a refusal or an exception reads as not saved", async () => {
  const next = { name: "Маяк", motion: false };
  expect(await saveResult(() => true, next)).toBe("saved");
  expect(await saveResult(async () => true, next)).toBe("saved");
  expect(await saveResult(async () => false, next)).toBe("failed");
  expect(
    await saveResult(() => {
      throw new Error("503");
    }, next),
  ).toBe("failed");
  expect(await saveResult(() => Promise.reject(new Error("409")), next)).toBe("failed");
});

test("general settings have no manual save, reset or duplicate About in any language", () => {
  for (const language of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}><View hosted onSave={() => true} /></LocaleProvider>,
    );
    expect(html).not.toMatch(/type="submit"|>About<|>О программе<|>Sobre</);
    expect(html).not.toContain(copy[language].reset);
    expect(html).not.toContain('role="status"');
    expect(copy[language].failed).toMatch(/\S{3,}/);
  }
});

test("the command boundaries: 9/10/100/101 percent, 0/1/4096/4097 GiB, fractions, signs, spaces, other digits", () => {
  const ok = { cpu: "10", memory: "10", disk: "1" };
  const command = (patch: Partial<typeof ok>) => installCommand("keel", { ...ok, ...patch });
  expect(command({})).toBe("HORNHOOF_INSTANCE=keel sh ~/Downloads/hornhoof-keel.sh install 10 10 1");
  expect(command({ cpu: "100", memory: "100", disk: "4096" })).toContain("install 100 100 4096");
  for (const cpu of ["9", "101", "0", "-10", "+10", "10.0", "1e1", " 10", "10 ", "", "١٠"])
    expect(command({ cpu }), `cpu ${cpu}`).toBeUndefined();
  for (const memory of ["9", "101", "99.5", "0x20"]) expect(command({ memory }), `memory ${memory}`).toBeUndefined();
  for (const disk of ["0", "4097", "-1", "1.0", "4096.5", "1 "]) expect(command({ disk }), `disk ${disk}`).toBeUndefined();
  expect(installCommand("a" + "b".repeat(31), ok)).toBeDefined();
  expect(installCommand("a" + "b".repeat(32), ok)).toBeUndefined();
});

test("whatever the draft holds, the command is only fixed words, the validated name and integers", () => {
  for (const instance of ["keel", "my-ship", "a1"]) {
    const text = installCommand(instance, { cpu: "50", memory: "60", disk: "70" })!;
    expect(text).toMatch(/^HORNHOOF_INSTANCE=[a-z][a-z0-9-]*[a-z0-9]? sh ~\/Downloads\/hornhoof-keel\.sh install \d+ \d+ \d+$/);
    expect(text).not.toMatch(/[;&|`$<>(){}\\"'\n]/);
  }
});

test("missing installation data shows 'no data' and never a default number or a copyable command", () => {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <LimitsEditor
        data={{ instance: null, machine: null, cpuPercent: null, ramPercent: null, quotaBytes: null }}
      />
    </LocaleProvider>,
  );
  expect(html.match(/No data|Unavailable/gi)?.length).toBeGreaterThanOrEqual(4);
  expect(html).not.toContain("<code");
  expect(html).toMatch(/<button[^>]*disabled=""[^>]*>/);
  expect(html).not.toMatch(/value="[0-9]/);
});

test("character is a project choice next to the local star animation, off until explicitly enabled", () => {
  for (const enabled of [false,true]) {
    const html=renderToStaticMarkup(<LocaleProvider initial="ru">
      <View hosted characterDecisions={enabled} onCharacterDecisions={async()=>true} />
    </LocaleProvider>);
    expect(html).toContain("Учитывать характер при принятии решений");
    expect(html.indexOf("Учитывать характер")).toBeGreaterThan(html.indexOf("Движение звёзд"));
    expect(html.match(/role="switch"[^>]*aria-checked="(true|false)"/g)?.at(-1)).toContain('aria-checked="'+enabled+'"');
  }
});
