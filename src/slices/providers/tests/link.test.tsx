import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { canCreateProfile, endpoint as localBase, type Catalog } from "../ui/web/client";
import ProviderLink, { LinkForm, shouldAutoLogin } from "../ui/web/ProviderLink";
import { words } from "../ui/web/wording";

test("the embedded form uses the host locale and never launches sign-in during render", () => {
  const connected = vi.fn();
  for (const [locale, word] of [
    ["en", "Loading profiles"],
    ["ru", "Загружаем профили"],
    ["pt-BR", "Carregando perfis"],
  ] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <ProviderLink embedded provider="Claude" name="Team" onConnected={connected} onCancel={vi.fn()} />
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
      endpoint="/api/workspace/crew"
      onCancel={vi.fn()}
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

test("model setup masks key inputs, clears key fields on read, and scrubs upstream error secrets", async () => {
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
  expect(keyField.value).toBe("");

  const secretError = new ApiError(401, "upstream rejected Bearer sk-secret-fixture-key-123");
  const shown = setupError(secretError, setupCopy.en);
  expect(shown).toBe(setupCopy.en.denied);
  expect(shown).not.toContain("sk-secret");
  expect(shown).not.toContain("Bearer");
});

test("remote catalogs gate profile creation by allowNew and allowLocalModels while preserving existing profiles, valid grants, and local setup", () => {
  const remote = "/api/workspace/machines/" + "a3".repeat(32) + "/providers";
  const sharedClaude: Catalog = {
    active: "p1",
    profiles: [{ id: "p1", name: "Air Lab", kind: "claude", calls: 0, limit: 0, week: 0 }],
    allowNew: false,
    allowLocalModels: false,
  };

  // Catalog fetch must finish before showing any model form or submit action.
  const loadingHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <ProviderLink endpoint={remote} provider="Local model" name="Air Lab" onConnected={vi.fn()} onCancel={vi.fn()} />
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
        onCancel={vi.fn()}
      />
    </LocaleProvider>,
  );
  expect(existingHtml).toContain("Air Lab");
  expect(existingHtml).toContain('type="submit"');
  expect(existingHtml).not.toContain(words.en.create);
  expect(existingHtml).not.toContain('value=""');
  expect(canCreateProfile(remote, sharedClaude, "claude")).toBe(false);
  expect(shouldAutoLogin(remote, sharedClaude, "claude", "Air Lab")).toBe(false);

  // Valid allowNew grant allows creating Claude/GLM, but local_model still requires allowLocalModels.
  const grantedNoLocal: Catalog = { ...sharedClaude, allowNew: true, allowLocalModels: false };
  const grantedHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <LinkForm
        endpoint={remote}
        provider="Claude"
        name="Air Lab"
        initialCatalog={grantedNoLocal}
        onConnected={vi.fn()}
        onCancel={vi.fn()}
      />
    </LocaleProvider>,
  );
  expect(grantedHtml).toContain(words.en.create);
  expect(canCreateProfile(remote, grantedNoLocal, "claude")).toBe(true);
  expect(canCreateProfile(remote, grantedNoLocal, "local_model")).toBe(false);
  expect(canCreateProfile(remote, { ...grantedNoLocal, allowLocalModels: true }, "local_model")).toBe(true);

  // Local host catalog does not advertise grant booleans and preserves local creation & auto-login.
  const localEmpty: Catalog = { active: "", profiles: [] };
  expect(canCreateProfile(localBase, localEmpty, "local_model")).toBe(true);
  expect(shouldAutoLogin(localBase, localEmpty, "claude", "Team")).toBe(true);
  const localModelHtml = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <LinkForm
        endpoint={localBase}
        provider="Local model"
        name="Ollama"
        initialCatalog={localEmpty}
        onConnected={vi.fn()}
        onCancel={vi.fn()}
      />
    </LocaleProvider>,
  );
  expect(localModelHtml).toContain('id="model-setup"');
  expect(localModelHtml).toContain('type="submit"');
});

test("no-creation remote without matching profiles shows localized actionable state and Back with no auto-login or form", () => {
  const remote = "/api/workspace/machines/" + "b4".repeat(32) + "/providers";
  const deniedAll: Catalog = {
    active: "p1",
    profiles: [{ id: "p1", name: "Air Lab", kind: "plan", calls: 0, limit: 0, week: 0 }],
    allowNew: false,
    allowLocalModels: false,
  };
  const deniedLocal: Catalog = { ...deniedAll, allowNew: true, allowLocalModels: false };

  for (const locale of ["en", "ru", "pt-BR"] as const) {
    for (const provider of ["Claude", "GLM"] as const) {
      const html = renderToStaticMarkup(
        <LocaleProvider initial={locale}>
          <LinkForm
            endpoint={remote}
            provider={provider}
            name="Air Lab"
            initialCatalog={deniedAll}
            onConnected={vi.fn()}
            onCancel={vi.fn()}
          />
        </LocaleProvider>,
      );
      expect(html).toContain(words[locale].noCreate);
      expect(html).toContain(words[locale].back);
      expect(html).not.toContain('type="submit"');
      expect(html).not.toContain("<select");
      expect(html).not.toContain('name="profile"');
      expect(html).not.toContain('id="model-setup"');
      if (locale !== "ru") expect(html).not.toMatch(/[а-яё]/i);
    }
    expect(shouldAutoLogin(remote, deniedAll, "claude", "Air Lab")).toBe(false);

    const localHtml = renderToStaticMarkup(
      <LocaleProvider initial={locale}>
        <LinkForm
          endpoint={remote}
          provider="Local model"
          name="Air Lab"
          initialCatalog={deniedLocal}
          onConnected={vi.fn()}
          onCancel={vi.fn()}
        />
      </LocaleProvider>,
    );
    expect(localHtml).toContain(words[locale].noLocalModels);
    expect(localHtml).toContain(words[locale].back);
    expect(localHtml).not.toContain('type="submit"');
    expect(localHtml).not.toContain('id="model-setup"');
    if (locale !== "ru") expect(localHtml).not.toMatch(/[а-яё]/i);
  }
});
