import { describe, expect, it, vi } from "vitest";
import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import Introduction from "../ui/web/Introduction";
import { profileProblem, saveProblem, submitProfile } from "../ui/web/model";

const profile = { name: "Ada", email: "ada@example.com", ship: "Keel" };
function steps(props: Partial<Parameters<typeof Introduction>[0]> = {}) {
  const html = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Introduction profile={profile} onProfile={async () => {}} {...props} />
    </LocaleProvider>,
  );
  const total = Number(/aria-valuemax="(\d+)"/.exec(html)?.[1]);
  const bar = /role="progressbar"[^>]*>(.*?)<\/div>/s.exec(html)?.[1] ?? "";
  const spans = (bar.match(/<span/g) ?? []).length;
  return { html, total, spans };
}

describe("wizard steps", () => {
  it("are the welcome, the profile and the connection", () => {
    const { total, spans } = steps({ connection: () => null });
    expect(total).toBe(3);
    expect(spans).toBe(3);
  });

  it("add the hull step only when the host passes one, which it does for two or more hulls", () => {
    const extra = { title: "Choose a hull", render: () => null };
    expect(steps({ extraStep: extra }).total).toBe(4);
  });

  it("open on the profile step with the form filled and the button free", () => {
    const { html } = steps({ initialStep: 2 });
    expect(html).toContain('value="Ada"');
    expect(html).toContain('value="ada@example.com"');
    expect(html).toContain('value="Keel"');
    // The profile step is the name, the email and the ship name, nothing else.
    expect(html.match(/<input/g)).toHaveLength(3);
    expect(html).not.toMatch(/<button[^>]*type="submit"[^>]*disabled/);
  });

  it("does not offer to change a registered email: the server takes a new one only by a letter to it", () => {
    const email = (html: string) => /<input[^>]*name="email"[^>]*>/.exec(html)?.[0];
    expect(email(steps({ initialStep: 2 }).html)).toContain("disabled");
    expect(email(steps({ initialStep: 2, profile: { ...profile, email: "" } }).html)).not.toContain("disabled");
  });
});

describe("profile step", () => {
  it("names the first wrong field and accepts the trimmed form", () => {
    expect(profileProblem({ name: "", email: "a@b.c", ship: "Keel" })).toBe("nameError");
    expect(profileProblem({ name: "x".repeat(65), email: "a@b.c", ship: "Keel" })).toBe("nameError");
    expect(profileProblem({ name: "Ada", email: "not-an-email", ship: "Keel" })).toBe("emailError");
    expect(profileProblem({ name: "Ada", email: "a@b.c", ship: "K" })).toBe("shipError");
    expect(profileProblem({ name: "Ada", email: "a@b.c", ship: "Ke!" })).toBe("shipError");
    expect(profileProblem(profile)).toBeUndefined();
    expect(profileProblem({ ...profile, password: "seven77" })).toBe("passwordError");
    expect(profileProblem({ ...profile, password: "eight888" })).toBeUndefined();
  });

  it("maps 409, 422 and a lost connection to a message", () => {
    expect(saveProblem({ status: 409 })).toBe("conflict");
    expect(saveProblem({ status: 422 })).toBe("emailError");
    expect(saveProblem({ status: 500 })).toBe("failed");
    expect(saveProblem(new TypeError("Failed to fetch"))).toBe("failed");
    expect(saveProblem(null)).toBe("failed");
  });

  it("keeps what was typed on a refusal, a bad form or a lost connection, and lets the person press again", async () => {
    const typed = { name: "  Ada ", email: " ada@example.com ", ship: " Мой корабль " };
    const kept = { name: "Ada", email: "ada@example.com", ship: "Мой корабль" };
    for (const [failure, problem] of [
      [Object.assign(new Error("conflict"), { status: 409 }), "conflict"],
      [Object.assign(new Error("invalid"), { status: 422 }), "emailError"],
      [new TypeError("Failed to fetch"), "failed"],
    ] as const) {
      const save = vi.fn().mockRejectedValueOnce(failure).mockResolvedValueOnce(undefined);
      const first = await submitProfile(typed, save);
      expect(first).toEqual({ next: kept, problem });
      const second = await submitProfile(first.next, save);
      expect(second).toEqual({ next: kept });
      expect(save).toHaveBeenCalledTimes(2);
    }
    const never = vi.fn();
    expect((await submitProfile({ ...typed, ship: "!" }, never)).problem).toBe("shipError");
    // A form that is not valid is refused even when it equals the saved one.
    const bad = { ...kept, ship: "!" };
    expect((await submitProfile(bad, never, { done: bad })).problem).toBe("shipError");
    expect(never).not.toHaveBeenCalled();
  });
});

describe("a new project", () => {
  const fresh = { name: "", email: "", ship: "" };
  const profileStep = (lang: "en" | "ru" | "pt-BR") =>
    renderToStaticMarkup(
      <LocaleProvider initial={lang}>
        <Introduction profile={fresh} onProfile={async () => {}} initialStep={2} />
      </LocaleProvider>,
    );

  it("starts with an empty ship name: the old Keel is neither a value nor a hint, in any language", () => {
    for (const lang of ["en", "ru", "pt-BR"] as const) {
      const html = profileStep(lang);
      const ship = /<input[^>]*name="ship"[^>]*>/.exec(html)?.[0] ?? "";
      expect(ship, lang).not.toBe("");
      expect(ship, lang).not.toMatch(/Keel|Киль/);
      expect(ship, lang).not.toMatch(/value="[^"]+"/);
    }
  });
});

describe("wizard languages", () => {
  const visible = (lang: "en" | "ru" | "pt-BR", initialStep: 1 | 2 | 3) =>
    renderToStaticMarkup(
      <LocaleProvider initial={lang}>
        <Introduction profile={profile} onProfile={async () => {}} connection={() => null} initialStep={initialStep} />
      </LocaleProvider>,
    )
      .replace(/<[^>]*>/g, " ")
      .replace(/\s+/g, " ");

  it("speaks RU and pt-BR on each of the three steps, with the text of the English step replaced", () => {
    for (const step of [1, 2, 3] as const) {
      const en = visible("en", step);
      const ru = visible("ru", step);
      const pt = visible("pt-BR", step);
      for (const text of [en, ru, pt]) {
        expect(text).not.toMatch(/(?:Step|Шаг|Etapa)\s+[1-4]\s+(?:of|из|de)/i);
        expect(text).not.toMatch(/Starting hull|Стартовый корпус|Casco inicial/);
      }
      expect(ru).toMatch(/[А-Яа-я]{4}/);
      expect(ru).not.toBe(en);
      expect(pt).not.toBe(en);
      expect(pt).not.toBe(ru);
    }
  });
});

describe("continuing a project with its own ship name", () => {
  const ada = { name: "Ada", email: "ada@example.com" };

  it("keeps the name the project already has, even one saved under an older rule, until it is changed", () => {
    for (const old of ["K", "Keel №1", "Ship_1"]) {
      expect(profileProblem({ ...ada, ship: old }, old), old).toBeUndefined();
      expect(profileProblem({ ...ada, ship: old }), old).toBe("shipError");
      expect(profileProblem({ ...ada, ship: old + "?" }, old), old + "?").toBe("shipError");
    }
    // An empty or over-long saved name is not kept: the server refuses it, so it has to be typed again.
    expect(profileProblem({ ...ada, ship: "" }, "")).toBe("shipError");
    expect(profileProblem({ ...ada, ship: "a".repeat(33) }, "a".repeat(33))).toBe("shipError");
  });
});
