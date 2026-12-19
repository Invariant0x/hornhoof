import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { command, endpoint, listMachines } from "../ui/web/client";
import View from "../ui/web/view";

test("pairing and sharing are distinct explicit actions in all three languages", () => {
  for (const [language, pair, share] of [
    ["en", "Connect computer", "Share profiles"],
    ["ru", "Подключить компьютер", "Открыть доступ"],
    ["pt-BR", "Conectar computador", "Compartilhar perfis"],
  ] as const) {
    const markup = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <View />
      </LocaleProvider>,
    );
    expect(markup).toContain(pair);
    expect(markup).toContain(share);
    expect(markup).not.toContain("#machine=");
  }
});

test("host receives only remote machines and the link goes in a same-origin POST body", async () => {
  const machine = { id: "a".repeat(64), name: "Studio", platform: "Hornhoof", online: true };
  const link = "https://studio.example/#machine=fixture";
  const fetch = vi
    .fn()
    .mockResolvedValueOnce(Response.json({ remotes: [machine], peers: [{}] }))
    .mockResolvedValueOnce(Response.json({ id: machine.id }));
  vi.stubGlobal("fetch", fetch);
  try {
    expect(await listMachines()).toEqual([machine]);
    await command("pair", { link, name: "Desk" });
    expect(fetch).toHaveBeenLastCalledWith(
      endpoint + "/pair",
      expect.objectContaining({
        mode: "same-origin",
        cache: "no-store",
        redirect: "error",
        method: "POST",
        body: JSON.stringify({ link, name: "Desk" }),
      }),
    );
  } finally {
    vi.unstubAllGlobals();
  }
});
