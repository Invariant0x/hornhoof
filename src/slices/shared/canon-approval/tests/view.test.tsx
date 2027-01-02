import { isValidElement, type ReactNode } from "react";
import { afterEach, describe, expect, test, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import CanonApproval, { ApprovalScreen, type ScreenProps } from "../ui/web/view";
import { copy } from "../ui/web/labels";
import { approve, BASE, decline, fetchDiff, fetchOverview, type Diff, type Overview } from "../ui/web/client";
import { mayApprove } from "../ui/web/model";
import styles from "../ui/web/canon.module.css";

// With `on`, the hooks of the whole screen live in these cells, so the test can call it without a DOM. Off, React's own.
const hooks = vi.hoisted(() => ({ on: false, at: 0, cells: [] as { value: unknown }[] }));
const cell = (initial: unknown) => (hooks.cells[hooks.at++] ??= { value: initial });
vi.mock("react", async (original) => {
  const actual = await original<typeof import("react")>();
  return {
    ...actual,
    useState: (initial: unknown) => {
      if (!hooks.on) return actual.useState(initial);
      const own = cell(initial);
      return [own.value, (next: unknown) => (own.value = next)];
    },
    useRef: (initial: unknown) => {
      if (!hooks.on) return actual.useRef(initial);
      const own = cell({ current: initial });
      return own.value;
    },
    useCallback: (run: () => void, deps: unknown[]) => (hooks.on ? run : actual.useCallback(run, deps)),
    useEffect: (run: () => void, deps: unknown[]) => {
      if (!hooks.on) return actual.useEffect(run, deps);
      const own = cell(false);
      if (!own.value) {
        own.value = true;
        run();
      }
    },
  };
});
vi.mock("#locale", async (original) => {
  const actual = await original<typeof import("#locale")>();
  return { ...actual, useCopy: (words: typeof copy) => (hooks.on ? words.en : actual.useCopy(words)) };
});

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
  becomes_errors: { rules: 2, removed: 1 },
  migration: "move docs/ to decisions/",
  compat: ["web-server"],
};
const overview: Overview = {
  active: { release_id: "1.0-aaaaaaaaaaaa" },
  candidates: [
    { release_id: "1.0-aaaaaaaaaaaa", verified: true, approved: true },
    { release_id: "2.0-0123456789ab", verified: true, approved: false },
    { release_id: "3.0-bbbbbbbbbbbb", verified: false, approved: false },
  ],
  integrity: { ok: true },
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
    stub(403, { error: "Only the owner of the system can do this", code: "not_system_owner" });
    await expect(fetchOverview()).rejects.toMatchObject({ status: 403, message: "Only the owner of the system can do this" });
  });
});

const find = (node: ReactNode): ScreenProps | undefined => {
  if (Array.isArray(node)) return node.map(find).find(Boolean);
  if (!isValidElement<{ children?: ReactNode }>(node)) return undefined;
  return node.type === ApprovalScreen ? (node.props as unknown as ScreenProps) : find(node.props.children);
};
const settle = () => new Promise((done) => setTimeout(done));

describe("an answer that comes late", () => {
  afterEach(() => {
    hooks.on = false;
    vi.unstubAllGlobals();
  });

  const open = async () => {
    const answers = new Map<string, (body: unknown) => void>();
    vi.stubGlobal("fetch", (url: string) => {
      if (url === BASE) return Promise.resolve(new Response(JSON.stringify(overview)));
      return new Promise<Response>((done) => answers.set(url.replace(/.*[=/]/, ""), (body) => done(new Response(JSON.stringify(body)))));
    });
    Object.assign(hooks, { on: true, cells: [] });
    const show = () => {
      hooks.at = 0;
      return find(CanonApproval());
    };
    show();
    await settle();
    const answer = async (key: string, body: unknown) => {
      answers.get(key)!(body);
      await settle();
    };
    return { show, answer };
  };

  test("the answer for an earlier pick does not cover the later one", async () => {
    const { show, answer } = await open();
    show()!.onPick("first");
    show()!.onPick("second");
    await answer("second", { ...diff, release_id: "second" });
    await answer("first", { ...diff, release_id: "first" });
    expect(show()!.diff?.release_id).toBe("second");
  });

  test("a pick still on its way does not cover the result of a decision", async () => {
    const { show, answer } = await open();
    show()!.onPick("first");
    await answer("first", diff);
    show()!.onPick("second");
    show()!.onDecline();
    await answer("decline", { already: false });
    await answer("second", { ...diff, release_id: "second" });
    expect(show()!.diff).toBeUndefined();
    expect(show()!.result).toBe(copy.en.declined);
  });

  test("a decision whose answer was lost is not called a refusal, and the screen stays while it is read again", async () => {
    const { show, answer } = await open();
    show()!.onPick("first");
    await answer("first", diff);
    let reread: (answer: Response) => void = () => {};
    vi.stubGlobal("fetch", (url: string) =>
      url === BASE ? new Promise<Response>((done) => (reread = done)) : Promise.reject(new TypeError("Failed to fetch")),
    );
    show()!.onDecline();
    await settle();
    expect(show()?.result).toBeTruthy();
    expect(show()!.result).not.toContain("refused");
    reread(new Response(JSON.stringify(overview)));
    await settle();
    expect(show()!.busy).toBe(false);
  });
});

describe("scrolling inside Window", () => {
  afterEach(() => {
    hooks.on = false;
    vi.unstubAllGlobals();
  });

  test("renders the root inside a scrollable panel container distinct from the card", () => {
    // The scroll rule (`height: 100%; overflow: auto`) lives in canon.module.css; vitest serves CSS modules
    // without their text, so this checks the binding of the outer wrapper distinct from CutFrame's card class.
    vi.stubGlobal("fetch", () => new Promise<Response>(() => {}));
    Object.assign(hooks, { on: true, at: 0, cells: [] });
    const root = CanonApproval();
    expect(isValidElement<{ className?: string; children?: ReactNode }>(root)).toBe(true);
    if (!isValidElement<{ className?: string; children?: ReactNode }>(root)) return;
    expect(root.type).toBe("div");
    expect(root.props.className).toBe(styles.panel);
    expect(styles.panel).toBeTruthy();
    expect(styles.panel).not.toBe(styles.card);
    expect(isValidElement<{ className?: string }>(root.props.children)).toBe(true);
    if (isValidElement<{ className?: string }>(root.props.children)) {
      expect(root.props.children.props.className).toBe(styles.card);
    }
  });
});

describe("result notice role", () => {
  afterEach(() => {
    hooks.on = false;
    vi.unstubAllGlobals();
  });

  test("pick and decision failures render as alerts while successes stay status notices", async () => {
    expect(screen({ result: "Saved" })).toMatch(/role="status"[^>]*>Saved/);
    expect(screen({ result: "Failed", resultError: true })).toMatch(/role="alert"[^>]*>Failed/);

    let declineStatus = 409;
    vi.stubGlobal("fetch", (url: string) => {
      if (url === BASE) return Promise.resolve(new Response(JSON.stringify(overview)));
      if (url.endsWith("=bad")) return Promise.resolve(new Response(JSON.stringify({ error: "Tampered" }), { status: 409 }));
      if (url.endsWith("=ok")) return Promise.resolve(new Response(JSON.stringify(diff)));
      return Promise.resolve(
        new Response(JSON.stringify(declineStatus === 200 ? { already: false } : { error: "Stale" }), { status: declineStatus }),
      );
    });
    Object.assign(hooks, { on: true, cells: [] });
    const show = () => {
      hooks.at = 0;
      return find(CanonApproval());
    };
    show();
    await settle();

    show()!.onPick("bad");
    await settle();
    expect(show()!.result).toContain("Tampered");
    expect(show()!.resultError).toBe(true);

    show()!.onPick("ok");
    await settle();
    show()!.onDecline();
    await settle();
    expect(show()!.result).toContain("Stale");
    expect(show()!.resultError).toBe(true);

    declineStatus = 200;
    show()!.onDecline();
    await settle();
    expect(show()!.result).toBe(copy.en.declined);
    expect(show()!.resultError).toBeFalsy();
  });
});
