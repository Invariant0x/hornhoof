import { afterEach, describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import Introduction from "../ui/web/Introduction";
import introductionSource from "../ui/web/Introduction.tsx?raw";
import { afterWizard, introduction } from "../ui/web/onboarding";
import {
  clearDraft,
  keepDraft,
  leaveWizard,
  profileSaver,
  readDraft,
  saveDraft,
  wizardStart,
  type Profile,
} from "../ui/web/model";

// The wizard of the first run. There is no DOM in this project's test tools, so the behaviour lives in pure
// functions of the model (the component only wires them) and the component is read as markup, with the
// browser's sessionStorage replaced by a plain map.

const KEY = "welcome.draft";
const none: Profile = { name: "", email: "", ship: "" };
const ada: Profile = { name: "Ada", email: "ada@example.com", ship: "Keel" };

function memoryStorage() {
  const map = new Map<string, string>();
  return {
    getItem: (key: string) => map.get(key) ?? null,
    setItem: (key: string, value: string) => void map.set(key, String(value)),
    removeItem: (key: string) => void map.delete(key),
    keys: () => [...map.keys()],
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
});

const markup = (lang: "en" | "ru" | "pt-BR", props: Partial<Parameters<typeof Introduction>[0]> = {}) =>
  renderToStaticMarkup(
    <LocaleProvider initial={lang}>
      <Introduction profile={none} onProfile={async () => {}} {...props} />
    </LocaleProvider>,
  );
const value = (html: string, field: string) =>
  new RegExp(`<input[^>]*name="${field}"[^>]*>`).exec(html)?.[0].match(/value="([^"]*)"/)?.[1];

describe("К1 the draft of the wizard survives the wizard going away", () => {
  it("a mounted wizard with an empty profile gets the three fields and the step back from sessionStorage", () => {
    const storage = memoryStorage();
    storage.setItem(KEY, JSON.stringify({ name: "Ada", email: "ada@example.com", ship: "Keel" }));
    vi.stubGlobal("sessionStorage", storage);
    const html = markup("en");
    expect(value(html, "name")).toBe("Ada");
    expect(value(html, "email")).toBe("ada@example.com");
    expect(value(html, "ship")).toBe("Keel");
    expect(html).toContain("Profile and ship");
  });

  it("the draft never covers a value that came from the server in the profile; it fills only what is empty", () => {
    const storage = memoryStorage();
    storage.setItem(KEY, JSON.stringify({ name: "Draft", email: "draft@example.com", ship: "Keel" }));
    vi.stubGlobal("sessionStorage", storage);
    const html = markup("en", { profile: { name: "Server", email: "", ship: "" } });
    expect(value(html, "name")).toBe("Server");
    expect(value(html, "email")).toBe("draft@example.com");
    expect(value(html, "ship")).toBe("Keel");
  });

  it("stores exactly the name, the email and the ship: no step, no token and no other field", () => {
    const storage = memoryStorage();
    const wider = { ...ada, step: 2, token: "secret", password: "x", ownerToken: "y" };
    saveDraft(storage, wider);
    expect(storage.keys()).toEqual([KEY]);
    const stored = JSON.parse(storage.getItem(KEY) ?? "null");
    expect(Object.keys(stored).sort()).toEqual(["email", "name", "ship"]);
    expect(storage.getItem(KEY)).not.toMatch(/secret|password|ownerToken|step/);
    expect(readDraft(storage)).toEqual(ada);
  });

  it("a mount after an unmount starts from the draft: the fields come back and the profile step is open", () => {
    const storage = memoryStorage();
    saveDraft(storage, ada);
    expect(wizardStart({ profile: none, draft: readDraft(storage) })).toMatchObject({ step: 2, data: ada });
    expect(wizardStart({ profile: none, initialStep: 1, draft: ada })).toMatchObject({ step: 2, data: ada });
    // Without a draft, or with an empty one, the wizard opens where the host said.
    expect(wizardStart({ profile: none })).toMatchObject({ step: 1, data: none });
    expect(wizardStart({ profile: none, draft: none })).toMatchObject({ step: 1, data: none });
    // A draft is only a draft: an unreadable or foreign one is not trusted.
    storage.setItem(KEY, "not json");
    expect(readDraft(storage)).toBeUndefined();
    storage.setItem(KEY, JSON.stringify({ name: 5, email: [], ship: null }));
    expect(readDraft(storage)).toBeUndefined();
  });

  it("a draft does not move a host that opened the wizard on connecting: no fields, the connection stays", () => {
    expect(wizardStart({ profile: none, initialStep: 3, draft: ada }).step).toBe(3);
    const storage = memoryStorage();
    saveDraft(storage, ada);
    vi.stubGlobal("sessionStorage", storage);
    const html = markup("en", { initialStep: 3, connection: () => <p>connect-here</p> });
    expect(html).not.toContain("<input");
    expect(html).toContain("connect-here");
  });

  it("a saved profile removes the draft, a refused one keeps it", async () => {
    const storage = memoryStorage();
    saveDraft(storage, ada);
    const refuse = vi.fn().mockRejectedValue(Object.assign(new Error("down"), { status: 500 }));
    const failed = await profileSaver(refuse, { storage, memory: {} })(ada);
    expect(failed.problem).toBe("failed");
    expect(readDraft(storage)).toEqual(ada);
    const accept = vi.fn().mockResolvedValue(undefined);
    expect((await profileSaver(accept, { storage, memory: {} })(ada)).problem).toBeUndefined();
    expect(storage.keys()).toEqual([]);
  });

  it("closing the wizard (the Close button or Escape, both end in onClose) removes the draft and the page memory, then closes", () => {
    const storage = memoryStorage();
    const memory = { saved: ada };
    saveDraft(storage, ada);
    const close = vi.fn(() => expect(storage.keys()).toEqual([]));
    leaveWizard(storage, close, memory);
    expect(close).toHaveBeenCalledTimes(1);
    expect(storage.keys()).toEqual([]);
    expect(memory).toEqual({});
    clearDraft(storage);
    expect(storage.keys()).toEqual([]);
  });

  it("a typed form is kept as the draft, unless it is the saved one or an empty one", () => {
    const storage = memoryStorage();
    // Another form than the saved one: kept, with exactly the three fields.
    keepDraft(storage, { ...ada, ship: "Keel II" }, ada);
    expect(storage.keys()).toEqual([KEY]);
    expect(Object.keys(JSON.parse(storage.getItem(KEY) ?? "null")).sort()).toEqual(["email", "name", "ship"]);
    expect(readDraft(storage)).toEqual({ ...ada, ship: "Keel II" });
    // The form equal to the saved one is not a draft: the earlier draft goes.
    keepDraft(storage, ada, ada);
    expect(storage.keys()).toEqual([]);
    // An empty form leaves no draft either, with or without a saved form.
    keepDraft(storage, { ...ada, ship: "Keel II" });
    expect(storage.keys()).toEqual([KEY]);
    keepDraft(storage, none, ada);
    expect(storage.keys()).toEqual([]);
    keepDraft(storage, ada);
    keepDraft(storage, none);
    expect(storage.keys()).toEqual([]);
  });

  it("the component takes its start, its saver and its leaving from these functions, not from its own copies", () => {
    const text = introductionSource;
    expect(text).toContain("wizardStart(");
    expect(text).toContain("profileSaver(");
    expect(text).toContain("leaveWizard(");
    expect(text).toContain("keepDraft(");
  });
});

describe("К2 a repeated confirmation sends nothing a second time", () => {
  it("two fast submits of the same form call the save once, and both get the one answer", async () => {
    let release: () => void = () => {};
    const save = vi.fn(() => new Promise<void>((done) => (release = done)));
    const submit = profileSaver(save, { memory: {} });
    const first = submit(ada);
    const second = submit(ada);
    release();
    const [a, b] = await Promise.all([first, second]);
    expect(save).toHaveBeenCalledTimes(1);
    expect(a).toEqual({ next: ada });
    expect(b).toEqual({ next: ada });
  });

  it("a form that was refused is sent again by the next submit, after the first answer", async () => {
    const save = vi
      .fn()
      .mockRejectedValueOnce(Object.assign(new Error("down"), { status: 500 }))
      .mockResolvedValueOnce(undefined);
    const submit = profileSaver(save, { memory: {} });
    expect((await submit(ada)).problem).toBe("failed");
    expect((await submit(ada)).problem).toBeUndefined();
    expect(save).toHaveBeenCalledTimes(2);
  });

  it("after a mount that came after a saved submit, the same form is not sent and the wizard goes on", async () => {
    const memory = {};
    const save = vi.fn().mockResolvedValue(undefined);
    expect(await profileSaver(save, { memory })(ada)).toEqual({ next: ada });
    // The wizard was unmounted and mounted again: a new saver, the same memory of the page.
    const again = await profileSaver(save, { memory })({ ...ada, ship: " Keel " });
    expect(again).toEqual({ next: ada });
    expect(save).toHaveBeenCalledTimes(1);
    // A changed form is a new decision.
    await profileSaver(save, { memory })({ ...ada, ship: "Keel II" });
    expect(save).toHaveBeenCalledTimes(2);
  });

  it("a 409 from the host keeps the draft and the same form calls the save again", async () => {
    const storage = memoryStorage();
    const exists = Object.assign(new Error("exists"), { status: 409 });
    const save = vi.fn(async () => Promise.reject(exists));
    const send = () => profileSaver(save, { storage, memory: {} })(ada);
    saveDraft(storage, ada);
    expect((await send()).problem).toBe("conflict");
    expect(readDraft(storage)).toEqual(ada);
    expect((await send()).problem).toBe("conflict");
    expect(save).toHaveBeenCalledTimes(2);
  });

  it("the component keeps that memory outside itself, so a remount sees it", () => {
    expect(introductionSource).toMatch(/profileSaver\(\s*onProfile/);
  });
});

describe("К3 a started project goes through the wizard without sending anything", () => {
  it("a profile that is already whole is the saved one: Begin, then Continue with no change does not call onProfile", async () => {
    const start = wizardStart({ profile: ada, initialStep: 1 });
    expect(start.step).toBe(1);
    expect(start.data).toEqual(ada);
    const save = vi.fn().mockResolvedValue(undefined);
    const result = await profileSaver(save, { memory: { saved: start.saved }, kept: ada.ship })(start.data);
    expect(save).not.toHaveBeenCalled();
    expect(result).toEqual({ next: ada });
  });

  it("an empty or half-filled profile is not a saved one, and an edit after the start is sent", async () => {
    expect(wizardStart({ profile: none }).saved).toBeUndefined();
    expect(wizardStart({ profile: { ...ada, email: "" } }).saved).toBeUndefined();
    const save = vi.fn().mockResolvedValue(undefined);
    const start = wizardStart({ profile: ada });
    await profileSaver(save, { memory: { saved: start.saved } })({ ...ada, name: "Ada L" });
    expect(save).toHaveBeenCalledTimes(1);
  });
});

describe("К5 where the wizard leads when it ends", () => {
  it("to the first officer when a subscription is connected and the seat is not gone, otherwise to the board", () => {
    // "seat" is the empty place the host fills before the dialog, so it leads to the officer as well.
    expect(afterWizard({ connected: true, officer: "present" })).toBe("officer");
    expect(afterWizard({ connected: true, officer: "seat" })).toBe("officer");
    expect(afterWizard({ connected: true, officer: "gone" })).toBe("board");
    for (const officer of ["present", "seat", "gone"] as const) {
      expect(afterWizard({ connected: false, officer })).toBe("board");
    }
  });
});

describe("К6 the wizard has no template step and no goal or sum", () => {
  const langs = ["en", "ru", "pt-BR"] as const;
  const everywhere = () =>
    langs.flatMap((lang) =>
      ([1, 2, 3] as const).map((step) => markup(lang, { initialStep: step, connection: () => null })),
    );

  it("there is no template step and no goal or sum field, in the markup or in the words of any language", () => {
    const words = JSON.stringify(introduction);
    for (const text of [...everywhere().map((html) => html.replace(/(?:class|style)="[^"]*"/g, "")), words]) {
      expect(text).not.toMatch(/templat|goal|capital|budget|шаблон|цел[ьи]|сумм|objetivo|modelo|meta\b/i);
    }
    for (const html of everywhere()) {
      expect(html).not.toMatch(/<input[^>]*name="(?:goal|capital|budget|sum|amount|template)"/);
    }
  });
});
