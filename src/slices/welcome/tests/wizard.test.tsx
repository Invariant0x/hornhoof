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
  it("are the welcome, the profile and the connection: no team template, no goal, no starting sum", () => {
    const { html, total, spans } = steps({ connection: () => null });
    expect(total).toBe(3);
    expect(spans).toBe(3);
    // Visible words only: the progress bar carries a grid-template style.
    const hit = /(template|goal|capital|budget)/i.exec(html.replace(/(class|style)="[^"]*"/g, ""));
    expect(hit).toBeNull();
  });

  it("add the hull step only when the host passes one, which it does for two or more hulls", () => {
    const extra = { title: "Choose a hull", render: () => null };
    expect(steps({ extraStep: extra }).total).toBe(4);
    expect(steps({}).total).toBe(3);
  });

  it("open on the profile step with the form filled and the button free", () => {
    const { html } = steps({ initialStep: 2 });
    expect(html).toContain('value="Ada"');
    expect(html).toContain('value="ada@example.com"');
    expect(html).toContain('value="Keel"');
    expect(html).not.toMatch(/<button[^>]*type="submit"[^>]*disabled/);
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
    expect(never).not.toHaveBeenCalled();
  });
});
