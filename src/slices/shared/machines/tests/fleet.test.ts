import { afterEach, expect, test, vi } from "vitest";
import {
  JOIN_SUBCOMMAND,
  SHARE_DEFAULT,
  canRevoke,
  joinCommand,
  parseShare,
  usedLine,
  type FleetMachine,
} from "../ui/web/model";
import { fleet, fleetCode, issueCode, revokeMachine } from "../ui/web/client";
import { copy } from "../ui/web/copy";
import clientSource from "../ui/web/client.ts?raw";
import modelSource from "../ui/web/model.ts?raw";

afterEach(() => vi.unstubAllGlobals());

const code = "A".repeat(20) + "b".repeat(20) + "_-9";
const origin = "https://studio.example";
/** The id of the server (64 lower-case hex: the digest of its key), which the machine signs for. */
const server = "ab".repeat(32);

test("F69: a share is a whole number from 10 to 100, 50 by default, and nothing else", () => {
  expect(SHARE_DEFAULT).toBe(50);
  for (const ok of ["10", "50", "99", "100"]) expect(parseShare(ok), ok).toBe(Number(ok));
  for (const bad of ["", "9", "101", "0", "-10", "5.5", "1e2", " 50", "50 ", "0x20", "５０", "50;", "abc", "010"]) {
    expect(parseShare(bad), JSON.stringify(bad)).toBeUndefined();
  }
});

test("F69: the command is a fixed line with the address of the project, the code and two shares — checked, never typed text", () => {
  expect(code).toHaveLength(43);
  expect(JOIN_SUBCOMMAND).toBe("join");
  expect(joinCommand(origin, server, code, 30, 60, undefined, true)).toBe(
    `& ([scriptblock]::Create((Invoke-RestMethod '${origin}/install.ps1'))) '${origin}' 'join' '${origin}' '${server}' '${code}' '30' '60'`,
  );
  expect(joinCommand(origin, server, code, 30, 60)).toBe(`curl -fsS '${origin}/install.sh' | bash -s -- '${origin}' join ${origin} ${server} ${code} 30 60`);
  expect(joinCommand(door, server, code, 30, 60, print, false, origin)).toBe(
    `curl -fsS '${origin}/install.sh' | bash -s -- '${origin}' join ${door} ${server} ${code} ${print} 30 60`,
  );
  expect(joinCommand(door, server, code, 30, 60, print, false, "https://bad.example;whoami")).toBeUndefined();
  for (const private_ of ["http://127.0.0.1:8080", "http://192.168.1.10", "http://localhost"]) {
    expect(joinCommand(private_, server, code, 50, 50)).toBeUndefined();
  }
  for (const public_ of [
    "http://8.8.8.8",
    "http://172.32.0.1",
    "http://172.15.255.255",
    "http://192.169.1.1",
    "http://192.167.1.1",
    "http://11.0.0.1",
    "http://169.254.1.1",
    "http://[2001:db8::1]",
    "http://[fe80::1]",
    "http://[fe00::1]",
    "http://[fd12::1",
    "http://192.168.1.10:99999",
    "http://192.168.1.10:0",
    "http://192.168.1.10/",
    "http://192.168.1.256",
    "http://192.168.1.10;id",
  ]) {
    expect(joinCommand(public_, server, code, 50, 50), public_).toBeUndefined();
  }
  const badCodes = ["", code.slice(1), code + "A", code.replace("A", " "), code.replace("A", ";"), "$(reboot)".padEnd(43, "a"), code.replace("A", "+"), code.replace("A", "/"), code.replace("A", "=")];
  for (const bad of badCodes) expect(joinCommand(origin, server, bad, 50, 50), bad).toBeUndefined();
  const badOrigins = [
    "",
    null,
    undefined,
    42,
    "http://studio.example",
    "https://studio.example/",
    "https://studio.example/path",
    "https://user@studio.example",
    "https://studio.example; reboot",
    "https://studio.example && id",
    "javascript:alert(1)",
    "https://studio .example",
    "https://",
    "https://-x.example",
    "https://studio.example:99999x",
  ];
  for (const bad of badOrigins) expect(joinCommand(bad, server, code, 50, 50), String(bad)).toBeUndefined();
  for (const [cpu, ram] of [[9, 50], [50, 101], [5.5, 50], [50, Number.NaN], [-1, 50]]) {
    expect(joinCommand(origin, server, code, cpu, ram), `${cpu} ${ram}`).toBeUndefined();
  }
});

const machine = (over: Partial<FleetMachine> = {}): FleetMachine => ({
  id: "a".repeat(64),
  name: "Desk",
  ownerId: "alice",
  cpuPercent: 50,
  ramPercent: 50,
  online: true,
  revoked: false,
  agents: [],
  used: { cpuPercent: 0, ramPercent: 0 },
  ...over,
});
test("F69: any participant can disconnect a live machine", () => {
  expect(canRevoke(machine())).toBe(true);
  expect(canRevoke(machine({ ownerId: "bob" }))).toBe(true);
  expect(canRevoke(machine({ revoked: true }))).toBe(false);
  // Where an agent runs is the crew's to say: the screen has no rule, no call and no word for putting it on a machine.
  for (const source of [modelSource, clientSource]) expect(source).not.toMatch(/assign/i);
});

test("F69: the fleet calls are same-origin POSTs with exactly the agent, the machine or nothing", async () => {
  const fetch = vi.fn(async (_url: string, _init?: RequestInit) => Response.json({ machines: [], you: { id: "x", owner: false }, code, origin: "https://studio.example", expiresAt: 5 }));
  vi.stubGlobal("fetch", fetch);
  const base = "/api/shared/machines/fleet";
  const id = "a".repeat(64);
  const posts: [() => Promise<unknown>, string, unknown][] = [
    [() => issueCode(), base + "/code", {}],
    [() => revokeMachine(id), base + "/revoke", { machine: id }],
  ];
  for (const [call, url, body] of posts) {
    await call();
    expect(fetch).toHaveBeenLastCalledWith(
      url,
      expect.objectContaining({ mode: "same-origin", cache: "no-store", redirect: "error", method: "POST", body: JSON.stringify(body) }),
    );
  }
  await fleet();
  // The listing is at the slice's own address, where every screen reads.
  expect(fetch.mock.calls.at(-1)?.[0]).toBe("/api/shared/machines");
  await fleetCode();
  expect(fetch.mock.calls.at(-1)?.[0]).toBe(base + "/code");
  expect(fetch.mock.calls.at(-1)?.[1]?.method ?? "GET").toBe("GET");
});

const print = "0123456789abcdef".repeat(4);
const door = "https://192.168.1.20:7443";

test("F69 door: the command of the door carries the print of its key between the code and the shares, and only with the address of a door", () => {
  const line = (where: string, shares = "30 60") => `curl -fsS '${where}/install.sh' | bash -s -- '${where}' ${JOIN_SUBCOMMAND} ${where} ${server} ${code} ${print} ${shares}`;
  expect(joinCommand(door, server, code, 30, 60, print)).toBe(line(door));
  expect(joinCommand("https://10.0.0.5:7443", server, code, 50, 50, print)).toBe(line("https://10.0.0.5:7443", "50 50"));
  expect(joinCommand("https://[fd12:3456:789a::1]:7443", server, code, 10, 100, print, false, origin)).toContain("join https://[fd12:3456:789a::1]:7443");
  expect(joinCommand("https://127.0.0.1:7443", server, code, 50, 50, print)).toBe(line("https://127.0.0.1:7443", "50 50"));
  // Not the address of a door: a public address, a name, http, no port or one that is not.
  for (const bad of [
    "https://8.8.8.8:7443",
    "https://172.32.0.1:7443",
    "https://studio.example:7443",
    "https://studio.example",
    "http://192.168.1.20:7443",
    "https://192.168.1.20",
    "https://192.168.1.20:0",
    "https://192.168.1.20:70000",
    "https://192.168.1.20:7443/",
    "https://[2001:db8::1]:7443",
    "https://[fd12::1:7443",
  ]) {
    expect(joinCommand(bad, server, code, 50, 50, print), bad).toBeUndefined();
  }
  // Not a print: 64 lower-case hex digits and nothing else.
  for (const bad of ["", print.slice(1), print + "0", print.toUpperCase(), print.replace("0", "g"), ` ${print.slice(1)}`, `${print.slice(1)};`, 42, null]) {
    expect(joinCommand(door, server, code, 50, 50, bad), String(bad)).toBeUndefined();
  }
  // The code and the shares are checked as before.
  expect(joinCommand(door, server, code.slice(1), 50, 50, print)).toBeUndefined();
  expect(joinCommand(door, server, code, 9, 50, print)).toBeUndefined();
  // No print: the command is what it was.
  expect(joinCommand(origin, server, code, 30, 60, undefined)).toBe(`curl -fsS '${origin}/install.sh' | bash -s -- '${origin}' ${JOIN_SUBCOMMAND} ${origin} ${server} ${code} 30 60`);
});

test("F69: the machine list tells how much is taken in percent, in the three languages, and nothing in cores or megabytes", () => {
  const used = { cpuPercent: 37, ramPercent: 24 };
  expect(usedLine(copy.en.taken, used)).toBe("taken 37% CPU, 24% memory");
  expect(usedLine(copy.ru.taken, used)).toBe("занято 37% CPU, 24% памяти");
  expect(usedLine(copy["pt-BR"].taken, used)).toBe("ocupado: 37% da CPU, 24% da memória");
  for (const text of [copy.en.taken, copy.ru.taken, copy["pt-BR"].taken]) {
    expect(text).toContain("{cpu}");
    expect(text).toContain("{ram}");
  }
});

test("F69 step 4: the line names the server by its id (64 lower-case hex), between the address and the code; anything else gives no command", () => {
  expect(joinCommand(origin, server, code, 30, 60)).toBe(`curl -fsS '${origin}/install.sh' | bash -s -- '${origin}' ${JOIN_SUBCOMMAND} ${origin} ${server} ${code} 30 60`);
  expect(joinCommand(door, server, code, 30, 60, print)).toBe(
    `curl -fsS '${door}/install.sh' | bash -s -- '${door}' ${JOIN_SUBCOMMAND} ${door} ${server} ${code} ${print} 30 60`,
  );
  for (const bad of [undefined, null, 7, "", "ab".repeat(31), "ab".repeat(33), "AB".repeat(32), "zz".repeat(32), `${server} `, `${server};ls`, "x".repeat(64)]) {
    expect(joinCommand(origin, bad, code, 30, 60), String(bad)).toBeUndefined();
    expect(joinCommand(door, bad, code, 30, 60, print), String(bad)).toBeUndefined();
  }
});
