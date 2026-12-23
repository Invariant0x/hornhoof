import { afterEach, describe, expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import { ApprovalScreen, type ScreenProps } from "../ui/web/view";
import { approve, BASE, decline, fetchDiff, fetchOverview, type Diff, type Overview } from "../ui/web/client";
import { mayApprove } from "../ui/web/model";

const diff: Diff = {
  release_id: "2.0-0123456789ab",
  version: "2.0",
  sha256: "f".repeat(64),
  parent: "1.0-aaaaaaaaaaaa",
  active: "1.0-aaaaaaaaaaaa",
  rules: {
    added: [{ rule: "root.web-server.files[3]", value: "docs" }],
    removed: [{ rule: "legacy.rule", value: 1 }],
    changed: [{ rule: "slices.id.maxSegment", before: 48, after: 32 }],
  },
  projects: ["proj-a", "proj-b"],
  becomes_errors: { rules: 2, removed: 1, touched: 3, projects: 2 },
  migration: "move docs/ to decisions/",
  compat: ["web-server"],
};
const overview: Overview = {
  active: { release_id: "1.0-aaaaaaaaaaaa", since: 1, approved_by: "sys-owner" },
  candidates: [
    { release_id: "1.0-aaaaaaaaaaaa", verified: true, approved: true },
    { release_id: "2.0-0123456789ab", verified: true, approved: false },
    { release_id: "3.0-bbbbbbbbbbbb", verified: false, approved: false, code: "release_tampered" },
  ],
  integrity: { ok: true, lines: 4 },
  principal_id: "sys-owner",
};
const noop = () => undefined;
const screen = (props: Partial<ScreenProps> = {}, language: "en" | "ru" | "pt-BR" = "en") =>
  renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <ApprovalScreen overview={overview} typed="" onPick={noop} onType={noop} onApprove={noop} onDecline={noop} {...props} />
    </LocaleProvider>,
  );
const approveButton = (html: string) => /<button[^>]*>[^<]*Approve this edition/.exec(html)?.[0] ?? "";

describe("the exact edition and its consequences", () => {
  test("shows version, identifier and the whole hash, what changed and who is affected", () => {
    const html = screen({ diff });
    for (const text of ["2.0", "2.0-0123456789ab", "f".repeat(64), "root.web-server.files[3]", "legacy.rule", "slices.id.maxSegment", "48 → 32", "proj-a, proj-b", "move docs/ to decisions/", "web-server"]) {
      expect(html, text).toContain(text);
    }
  });

  test("shows an edition that does not match its hash as such, and cannot be picked", () => {
    const html = screen();
    expect(html).toContain("does not match its hash");
    expect(/<button[^>]*disabled[^>]*>3\.0-bbbbbbbbbbbb/.test(html)).toBe(true);
    expect(html).toContain("approved");
  });

  test("an empty list and no pick are said plainly", () => {
    expect(screen({ overview: { ...overview, candidates: [], active: null } })).toContain("There are no editions waiting.");
    expect(screen({ overview: { ...overview, active: null } })).toContain("No edition is active yet.");
    expect(screen()).toContain("Pick an edition");
  });

  test("speaks the three languages of the product", () => {
    expect(screen({ diff }, "ru")).toContain("Утвердить эту редакцию");
    expect(screen({ diff }, "pt-BR")).toContain("Aprovar esta edição");
  });
});

describe("the confirmation is typed by hand and only for this edition", () => {
  test("the button is off until the identifier matches exactly", () => {
    for (const typed of ["", "2.0", "2.0-0123456789AB", " 2.0-0123456789ab", "2.0-0123456789ab "]) {
      expect(approveButton(screen({ diff, typed })), typed).toContain("disabled");
      expect(mayApprove(typed, diff, overview, false), typed).toBe(false);
    }
    expect(approveButton(screen({ diff, typed: diff.release_id }))).not.toContain("disabled");
    expect(mayApprove(diff.release_id, diff, overview, false)).toBe(true);
  });

  test("it is off while a decision is being written and with no edition shown", () => {
    expect(mayApprove(diff.release_id, diff, overview, true)).toBe(false);
    expect(mayApprove(diff.release_id, undefined, overview, false)).toBe(false);
    expect(mayApprove(diff.release_id, diff, undefined, false)).toBe(false);
  });

  test("a broken history is shown with its line and stops both decisions", () => {
    const broken: Overview = { ...overview, integrity: { ok: false, line: 3, reason: "a line outside the chain" } };
    const html = screen({ overview: broken, diff, typed: diff.release_id });
    expect(html).toContain("broken at line 3: a line outside the chain");
    expect(approveButton(html)).toContain("disabled");
    expect(/<button[^>]*disabled[^>]*>Decline/.test(html)).toBe(true);
    expect(mayApprove(diff.release_id, diff, broken, false)).toBe(false);
  });

  test("the field asks for the identifier to be typed", () => {
    expect(screen({ diff }, "en")).toContain("Type the identifier of this edition to confirm");
  });
});

describe("what the screen sends", () => {
  afterEach(() => vi.unstubAllGlobals());
  const sent: { url: string; init: RequestInit }[] = [];
  const stub = (status = 200, body: unknown = { already: false }) => {
    sent.length = 0;
    vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
      sent.push({ url, init });
      return new Response(JSON.stringify(body), { status });
    });
  };

  test("approval names the edition, its hash, the active edition it saw and the typed identifier", async () => {
    stub();
    await approve(diff, diff.release_id);
    expect(sent[0]!.url).toBe(`${BASE}/approve`);
    expect(sent[0]!.init.method).toBe("POST");
    expect(JSON.parse(String(sent[0]!.init.body))).toEqual({ release_id: diff.release_id, sha256: diff.sha256, expected_active: diff.active, confirm: diff.release_id });
  });

  test("a decline carries the same proof and no typed identifier", async () => {
    stub();
    await decline(diff);
    expect(sent[0]!.url).toBe(`${BASE}/decline`);
    expect(JSON.parse(String(sent[0]!.init.body))).toEqual({ release_id: diff.release_id, sha256: diff.sha256, expected_active: diff.active });
  });

  test("the diff asks for the edition by its identifier, escaped", async () => {
    stub(200, diff);
    await fetchDiff("2.0-0123456789ab&x=1");
    expect(sent[0]!.url).toBe(`${BASE}/diff?release=2.0-0123456789ab%26x%3D1`);
  });

  test("a refusal reaches the screen as an error with the status and the server's words", async () => {
    stub(403, { error: "Это может только владелец системы", code: "not_system_owner" });
    await expect(fetchOverview()).rejects.toMatchObject({ status: 403, message: "Это может только владелец системы" });
  });
});
