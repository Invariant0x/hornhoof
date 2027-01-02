import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { canCreateProfile, signedInProfile, signIn, endpoint as localBase, type Catalog } from "../ui/web/client";
import ProviderLink, { LinkForm, shouldAutoLogin } from "../ui/web/ProviderLink";
import { words } from "../ui/web/wording";
// The list of `Select` exists only while it is open: a native one shows in static markup what is offered.
vi.mock("#controls", async (original) => ({
  ...(await original<typeof import("#controls")>()),
  Select: (p: import("#controls").SelectProps) => (
    <select name={p.name} aria-label={p["aria-label"]} disabled={p.disabled} defaultValue={p.value}>
      {p.options.map((o) => <option key={o.value} value={o.value}>{o.label}</option>)}
    </select>
  ),
}));

test("the embedded form uses the host locale and never launches sign-in during render", () => {
  const connected = vi.fn();
  for (const [locale, word] of [
    ["en", "Loading profiles"],
    ["ru", "Загружаем профили"],
    ["pt-BR", "Carregando perfis"],
  ] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <ProviderLink embedded provider="Claude" name="Team" onConnected={connected} onCancel={vi.fn()} onLocalModel={vi.fn()} />
      </LocaleProvider>,
    );
    expect(html).toContain(word);
    if (locale !== "ru") expect(html).not.toMatch(/[а-яё]/i);
    expect(html).not.toContain("oauth/authorize");
  }
  expect(connected).not.toHaveBeenCalled();
});

test("invalid machine endpoint does not render a sign-in form", () => {
  const html = renderToStaticMarkup(
    <ProviderLink
      provider="Claude"
      name="Team"
      endpoint="/api/shared/crew"
      onCancel={vi.fn()} onLocalModel={vi.fn()}
      onConnected={vi.fn()}
    />,
  );
  expect(html).not.toContain("<form");
  expect(html).toContain('role="alert"');
});

test("V2 model forms hide fixed settings and keep local keys optional", async () => {
  const { ModelSetup } = await import("../ui/web/model-setup");
  const render = (kind: "glm" | "local_model" | "custom_api") =>
    renderToStaticMarkup(<ModelSetup kind={kind} busy={false} />);
  const fixed = render("glm");
  expect(fixed).toMatch(/id="model-address-fields"[^>]*hidden/);
  expect(fixed).toMatch(/<input[^>]*required=""[^>]*name="key"|<input[^>]*name="key"[^>]*required/);
  const local = render("local_model");
  expect(local).toContain("http://localhost:11434/v1");
  expect(local.match(/<input[^>]*name="key"[^>]*>/)?.[0]).not.toContain("required");
  expect(render("custom_api")).toContain("https://openrouter.ai/api/v1");
});

test("Grok's link is the device page of xAI and nothing else", async () => {
  const { isGrokUrl } = await import("../ui/web/verification");
  expect(isGrokUrl("https://accounts.x.ai/oauth2/device?user_code=SZB8-YM92")).toBe(true);
  for (const url of [
    "https://accounts.x.ai/sign-in",
    "https://accounts.x.ai.example/oauth2/device?user_code=SZB8-YM92",
    "http://accounts.x.ai/oauth2/device?user_code=SZB8-YM92",
    "https://cursor.com/loginDeepControl",
  ])
    expect(isGrokUrl(url)).toBe(false);
});

test("Grok, like Codex and Kimi, signs in by a code that runs out", async () => {
  const { signsByCode } = await import("../ui/web/verification");
  for (const kind of ["plan", "kimi", "grok"]) expect(signsByCode(kind), kind).toBe(true);
  for (const kind of ["claude", "antigravity", "api"]) expect(signsByCode(kind), kind).toBe(false);
});

test("Kimi and Antigravity accept only their exact login boundaries", async () => {
  const { isGoogleUrl, isKimiUrl } = await import("../ui/web/verification");
  expect(isKimiUrl("https://auth.kimi.com/login?user_code=TEST-123")).toBe(true);
  expect(isKimiUrl("https://kimi.ai/login")).toBe(true);
  for (const url of [
    "http://kimi.com/login",
    "https://other.kimi.com.test",
    "https://user@kimi.ai",
    "https://kimi.ai:443/a",
  ])
    expect(isKimiUrl(url)).toBe(false);
  expect(isGoogleUrl("https://accounts.google.com/o/oauth2/auth?state=fixture")).toBe(true);
  expect(isGoogleUrl("https://accounts.google.com.example/o/oauth2/auth?state=fixture")).toBe(false);
});

test("model setup masks key inputs, keeps the typed key, and scrubs upstream error secrets", async () => {
  const { ModelSetup, modelValues, setupCopy, setupError } = await import("../ui/web/model-setup");
  const { ApiError } = await import("#api");
  for (const kind of ["glm", "custom_api", "local_model"] as const) {
    const html = renderToStaticMarkup(<ModelSetup kind={kind} busy={false} />);
    const keyInput = html.match(/<input[^>]*name="key"[^>]*>/)?.[0] ?? "";
    expect(keyInput).toContain('type="password"');
    expect(keyInput).toContain('autoComplete="off"');
    expect(keyInput).not.toContain('value="');
  }
  const keyField = { value: "sk-secret-fixture-key-123" } as HTMLInputElement;
  const form = {
    elements: {
      namedItem: (name: string) =>
        ({
          key: keyField,
          protocol: { value: "openai" },
          baseUrl: { value: "http://localhost:11434/v1" },
          model: { value: "llama3" },
        })[name] ?? null,
    },
  } as unknown as HTMLFormElement;
  const values = modelValues(form, "local_model");
  expect(values.key).toBe("sk-secret-fixture-key-123");
  // A refusal must not cost the typed key: the form drops it only when it goes away.
  expect(keyField.value).toBe("sk-secret-fixture-key-123");

  const secretError = new ApiError(401, "upstream rejected Bearer sk-secret-fixture-key-123");
  const shown = setupError(secretError, setupCopy.en);
  expect(shown).toBe(setupCopy.en.denied);
  expect(shown).not.toContain("sk-secret");
  expect(shown).not.toContain("Bearer");
  // A check that ran out of time is not a wrong key or address: the model was slow, and may be tried again.
  expect(setupError(new ApiError(504, ""), setupCopy.ru)).toBe(setupCopy.ru.slow);
  // A program on the ship's own computer that was not reached may listen there only.
  const unreached = new ApiError(502, "");
  expect(setupError(unreached, setupCopy.en, "http://localhost:11434/v1")).toContain(setupCopy.en.listen);
  expect(setupError(unreached, setupCopy.en, "https://openrouter.ai/api/v1")).toBe(setupCopy.en.failed);
});

test("a rejected key on another computer comes as 502 sign_in and still says the key was rejected", async () => {
  const { setupCopy, setupError } = await import("../ui/web/model-setup");
  const { ApiError } = await import("#api");
  const rejected = new ApiError(502, "Sign-in required", undefined, undefined, "sign_in");
  expect(setupError(rejected, setupCopy.en)).toBe(setupCopy.en.denied);
  expect(setupError(rejected, setupCopy.en, "http://localhost:11434/v1")).toBe(setupCopy.en.denied);
});

test("remote catalogs gate profile creation by allowNew while preserving existing profiles, a machine of the fleet, and local setup", () => {
  const remote = "/api/shared/machines/" + "a3".repeat(32) + "/providers";
  const sharedClaude: Catalog = {
    active: "p1",
    profiles: [{ id: "p1", name: "Air Lab", kind: "claude" }],
    allowNew: false,
  };

  // Catalog fetch must finish before showing any model form or submit action.
  const loadingHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <ProviderLink endpoint={remote} provider="Local model" name="Air Lab" onConnected={vi.fn()} onCancel={vi.fn()} onLocalModel={vi.fn()} />
    </LocaleProvider>,
  );
  expect(loadingHtml).toContain(words.en.loading);
  expect(loadingHtml).not.toContain('id="model-setup"');
  expect(loadingHtml).not.toContain('name="key"');
  expect(loadingHtml).not.toContain('type="submit"');

  // Existing shared profile without add grant: allow connecting it, hide New profile.
  const existingHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <LinkForm
        endpoint={remote}
        provider="Claude"
        name="Air Lab"
        initialCatalog={sharedClaude}
        onConnected={vi.fn()}
        onCancel={vi.fn()} onLocalModel={vi.fn()}
      />
    </LocaleProvider>,
  );
  expect(existingHtml).toContain("Air Lab");
  expect(existingHtml).toContain('type="submit"');
  expect(existingHtml).not.toContain(words.en.create);
  expect(existingHtml).not.toContain('value=""');
  expect(canCreateProfile(remote, sharedClaude)).toBe(false);
  expect(shouldAutoLogin(remote, sharedClaude, "claude", "Air Lab")).toBe(false);

  // A machine of the fleet says allowNew: every kind is created there as here.
  const granted: Catalog = { ...sharedClaude, allowNew: true };
  const grantedHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <LinkForm
        endpoint={remote}
        provider="Claude"
        name="Air Lab"
        initialCatalog={granted}
        onConnected={vi.fn()}
        onCancel={vi.fn()} onLocalModel={vi.fn()}
      />
    </LocaleProvider>,
  );
  expect(grantedHtml).toContain(words.en.create);
  expect(canCreateProfile(remote, granted)).toBe(true);

  // Local host catalog does not advertise grant booleans and preserves local creation & auto-login.
  const localEmpty: Catalog = { active: "", profiles: [] };
  expect(canCreateProfile(localBase, localEmpty)).toBe(true);
  expect(shouldAutoLogin(localBase, localEmpty, "claude", "Team")).toBe(true);
  const signedIn: Catalog = { active: "main", profiles: [{ id: "main", name: "Main", kind: "claude" }] };
  expect(shouldAutoLogin(localBase, signedIn, "claude", "Team", true)).toBe(true);
  expect(shouldAutoLogin(localBase, signedIn, "claude", "Team")).toBe(false);
  const localModelHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <LinkForm
        endpoint={localBase}
        provider="Local model"
        name="Ollama"
        initialCatalog={localEmpty}
        onConnected={vi.fn()}
        onCancel={vi.fn()} onLocalModel={vi.fn()}
      />
    </LocaleProvider>,
  );
  expect(localModelHtml).toContain('id="model-setup"');
  expect(localModelHtml).toContain('type="submit"');
});

test("a computer of an earlier version without matching profiles says it needs the update, with Back and no form", () => {
  const remote = "/api/shared/machines/" + "b4".repeat(32) + "/providers";
  const earlier: Catalog = {
    active: "p1",
    profiles: [{ id: "p1", name: "Air Lab", kind: "plan" }],
  };
  for (const locale of ["en", "ru", "pt-BR"] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <LinkForm
          endpoint={remote}
          provider="Claude"
          name="Air Lab"
          initialCatalog={earlier}
          onConnected={vi.fn()}
          onCancel={vi.fn()} onLocalModel={vi.fn()}
        />
      </LocaleProvider>,
    );
    expect(html).toContain(words[locale].machineUpdate);
    expect(html).toContain(words[locale].back);
    expect(html).not.toContain('type="submit"');
    expect(html).not.toContain("<select");
    if (locale !== "ru") expect(html).not.toMatch(/[а-яё]/i);
  }
  expect(shouldAutoLogin(remote, earlier, "claude", "Air Lab")).toBe(false);
});

test("a sign-in on another computer ends well though its selection stayed where it was", () => {
  const catalog: Catalog = {
    active: "",
    profiles: [{ id: "p2", name: "Tablet", kind: "plan" }],
  };
  const remote = "/api/shared/machines/" + "c5".repeat(32) + "/providers";
  expect(signedInProfile(remote, catalog, "plan", "p2").id).toBe("p2");
  expect(() => signedInProfile(remote, catalog, "plan", "gone")).toThrow();
  expect(() => signedInProfile(localBase, catalog, "plan", "p2")).toThrow();
});

test("a sign-in on another computer says which one under the provider's name", () => {
  const html = (computer?: string) =>
    renderToStaticMarkup(
      <LocaleProvider initial="ru">
        <LinkForm endpoint={localBase} provider="Codex" name="Codex" computer={computer} onConnected={vi.fn()} onCancel={vi.fn()} onLocalModel={vi.fn()} />
      </LocaleProvider>,
    );
  expect(html("Tablet")).toContain("<small>на компьютере Tablet</small>");
  expect(html()).toContain("<small>Codex</small>");
  const catalog: Catalog = { active: "", profiles: [{ id: "p2", name: "Codex", kind: "plan" }] };
  const choice = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <LinkForm endpoint={localBase} provider="Codex" name="Codex" computer="Tablet" initialCatalog={catalog} onConnected={vi.fn()} onCancel={vi.fn()} onLocalModel={vi.fn()} />
    </LocaleProvider>,
  );
  expect(choice).toContain("Профиль на компьютере Tablet");
});

test("F45-a: the heading of the local-model form is translated into every language", () => {
  const heading = (locale: "en" | "ru" | "pt-BR") =>
    renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <ProviderLink embedded provider="Local model" name="" onConnected={vi.fn()} onCancel={vi.fn()} onLocalModel={vi.fn()} />
      </LocaleProvider>,
    );
  expect(heading("en")).toContain("Local model");
  expect(heading("ru")).toContain("Локальная модель");
  expect(heading("ru")).not.toContain("Local model");
  expect(heading("pt-BR")).toContain("Modelo local");
  expect(heading("pt-BR")).not.toContain("Local model");
});

test("F45: signing in again offers that profile alone: no other, no new one, no release", () => {
  const catalog: Catalog = {
    active: "p1",
    profiles: [
      { id: "p1", name: "Work", kind: "claude" },
      { id: "p2", name: "Work", kind: "claude" },
    ],
    allowNew: true,
  };
  const form = (profileId: string) =>
    renderToStaticMarkup(
      <LocaleProvider initial="en">
        <LinkForm
          endpoint={localBase}
          provider="Claude"
          name="Work"
          profileId={profileId}
          initialCatalog={catalog}
          onConnected={vi.fn()}
          onCancel={vi.fn()} onLocalModel={vi.fn()}
        />
      </LocaleProvider>,
    );
  const html = form("p2");
  expect(html.match(/<option/g)).toHaveLength(1);
  expect(html).toContain('value="p2"');
  expect(html).not.toContain(words.en.create);
  expect(html).not.toContain(words.en.release);
  // A profile whose sign-in is gone is not listed: it is signed in by its id.
  const unlisted = form("p9");
  expect(unlisted).toContain('type="submit"');
  expect(unlisted).not.toContain(words.en.missing);
  expect(unlisted).not.toContain(words.en.create);
});

test("an http address needs no key, so one's own API can go on as a local model", async () => {
  const { ModelSetup, setupCopy } = await import("../ui/web/model-setup");
  const typed = { protocol: "openai" as const, baseUrl: "http://127.0.0.1:8080/v1", model: "qwen3", key: "" };
  const key = (baseUrl: string) =>
    renderToStaticMarkup(<ModelSetup kind="custom_api" busy={false} typed={{ ...typed, baseUrl }} />).match(/<input[^>]*name="key"[^>]*>/)![0];
  expect(key("http://127.0.0.1:8080/v1")).not.toContain("required");
  expect(key("https://openrouter.ai/api/v1")).toContain("required");
  const form = renderToStaticMarkup(<ModelSetup kind="local_model" busy={false} typed={typed} />);
  expect(form).toContain('value="http://127.0.0.1:8080/v1"');
  expect(form).toContain('value="qwen3"');
  expect(setupCopy.en).not.toHaveProperty("https");
});

test("a sign-in whose client is being fetched says so and asks again by itself", async () => {
  const fetching = { status: "fetching", client: "claude", version: "2.1.355" };
  const answers = [fetching, fetching, { status: "connected" }];
  const asked: string[] = [];
  vi.stubGlobal("fetch", vi.fn(async (url: string) => {
    asked.push(url);
    return new Response(JSON.stringify(answers.shift()), { headers: { "Content-Type": "application/json" } });
  }));
  const told: unknown[] = [];
  const session = { expectedProfile: "p1", attempt: "a1" };
  const login = await signIn("/api/shared/providers", session, new AbortController().signal, (now) => told.push(now), 0);
  expect(login.status).toBe("connected");
  expect(asked).toEqual(Array(3).fill("/api/shared/providers/login"));
  expect(told).toEqual([fetching, fetching, undefined]);
  // A download that fails leaves no line saying it is still coming.
  const fails = [new Response(JSON.stringify(fetching)), new Response(JSON.stringify({ error: "x", code: "client_update_download" }), { status: 502 })];
  vi.stubGlobal("fetch", vi.fn(async () => fails.shift()));
  told.length = 0;
  await expect(signIn("/api/shared/providers", session, new AbortController().signal, (now) => told.push(now), 0)).rejects.toThrow();
  expect(told).toEqual([fetching, undefined]);
  vi.unstubAllGlobals();
});

test("connecting Antigravity says what it accepts, with both links", () => {
  for (const [locale, line] of [
    ["en", "By connecting, you accept"],
    ["ru", "Подключая, вы принимаете"],
    ["pt-BR", "Ao conectar, você aceita"],
  ] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <LinkForm embedded endpoint={localBase} provider="Antigravity" name="Team" onConnected={vi.fn()} onCancel={vi.fn()} onLocalModel={vi.fn()} />
      </LocaleProvider>,
    );
    expect(html).toContain(line);
  }
});
