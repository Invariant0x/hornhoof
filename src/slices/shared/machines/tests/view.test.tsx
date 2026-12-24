import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { listMachines } from "../ui/web/client";
import View from "../ui/web/view";
import viewSource from "../ui/web/view.tsx?raw";
import copySource from "../ui/web/copy.ts?raw";

const withoutLinks = [
  "Connect computer",
  "Share profiles",
  "Подключить компьютер",
  "Открыть доступ",
  "Conectar computador",
  "Compartilhar perfis",
  "#machine=",
];

test("F69: the screen adds a machine with a code and shows no pairing or sharing by a link, in all three languages", () => {
  for (const [language, add] of [
    ["en", "Add machine"],
    ["ru", "Добавить машину"],
    ["pt-BR", "Adicionar máquina"],
  ] as const) {
    const markup = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <View />
      </LocaleProvider>,
    );
    expect(markup).toContain(add);
    for (const gone of withoutLinks) expect(markup, gone).not.toContain(gone);
  }
  for (const gone of withoutLinks) {
    expect(viewSource, gone).not.toContain(gone);
    expect(copySource, gone).not.toContain(gone);
  }
  for (const word of ['"pair"', '"issue"', '"cancel"']) expect(viewSource, word).not.toContain(word);
});

test("F69: the screen is built from the pure rules and never builds a command, a share or a right itself", () => {
  for (const name of ["joinCommand(", "parseShare(", "canRevoke("]) {
    expect(viewSource, name).toContain(name);
  }
  // The address in the command is the one the server gave with the code; the screen reads none from the page.
  expect(viewSource).toContain("issued.origin");
  expect(viewSource).not.toMatch(/location|window\.origin|document\.URL/);
  // Where an agent runs is the crew's to say: no assigning from this screen, in the code or in the words.
  expect(viewSource).not.toMatch(/assign/i);
  expect(copySource).not.toMatch(/assign|take off|снять|назначить|atribuir/i);
  expect(viewSource).not.toMatch(/sh ~\/Downloads|hornhoof-keel/);
  expect(viewSource).not.toMatch(/location\.origin\s*\+|\$\{[^}]*origin/);
});

test("F69: the host receives the local and active machines' resources from the same fleet response", async () => {
  const local = { dockerCpus: 8, dockerMemory: 1000, cpuPercent: 50, ramPercent: 70 };
  const resources = { ...local, dockerCpus: 4 };
  const machine = { id: "remote", name: "Studio", ownerId: "alice", online: true, resources };
  const machines = [machine, { ...machine, id: "old", revoked: true }];
  const fetch = vi.fn().mockResolvedValue(Response.json({ machines, local }));
  const receive = vi.fn();
  vi.stubGlobal("fetch", fetch);
  try {
    const result = await listMachines(undefined, receive);
    expect(fetch).toHaveBeenCalledOnce();
    expect(receive).toHaveBeenCalledWith({ local, remote: resources });
    expect(result.map((m) => m.id)).toEqual(["remote"]);
  } finally {
    vi.unstubAllGlobals();
  }
});
