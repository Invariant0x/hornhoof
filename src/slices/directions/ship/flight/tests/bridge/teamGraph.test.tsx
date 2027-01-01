import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { AtWork } from "#controls";
import { LocaleProvider } from "#locale";
import type { Directory, Member } from "@contract";
import { TeamMap } from "../../ui/web/bridge/TeamMap";
import { matchingBranches, teamGraph, type Branch } from "../../ui/web/bridge/teamGraph";

const agent = (id: string, managerId?: string): Member => ({
  id, kind: "agent", name: id, managerId, role: "Developer", subscriptionId: "s", department: "dev",
});
const owner: Member = { id: "cap", name: "Ivan", kind: "human", role: "Owner" };
const directory: Directory = {
  members: [
    owner, agent("Lead"), agent("Artist"), agent("3D"), agent("Research"), agent("Growth"),
    agent("Anna", "Lead"), agent("Beth", "Lead"), agent("Carl", "Lead"), agent("Local", "Artist"),
  ],
  subscriptions: [{ id: "s", provider: "Claude", ownerId: "cap", name: "Studio", enabled: true }],
  machines: [],
};
const contacts = Object.fromEntries(directory.members.filter((m) => m.kind === "agent")
  .map(({ id, name, role }) => [id, { name, role, subscription: "Studio", online: true, task: id === "Local" ? "Light pass" : undefined }]));
const departments = [{ id: "dev", name: "Engineering", leadId: "Lead" }];
const flatten = (rows: Branch[]): string[] => rows.flatMap((r) => [r.key, ...flatten(r.children)]);

describe("read-only bridge team map", () => {
  it("distinguishes five ownership edges, three reports, one local report", () => {
    const tree = teamGraph(directory, contacts, departments);
    expect(tree.roots).toHaveLength(1);
    const branches = tree.roots[0]!.children;
    expect(branches.map((n) => n.link)).toEqual(Array(5).fill("owner"));
    expect(branches[0]!.children.map((n) => n.link)).toEqual(["manager", "manager", "manager"]);
    expect(branches[1]!.children[0]!.person).toMatchObject({ id: "Local", ownerId: "cap", managerId: "Artist",
      contact: { task: "Light pass" } });
    expect(new Set(flatten(tree.roots)).size).toBe(10);
    expect(flatten(tree.roots)).toHaveLength(10);
    expect(tree.byDepartment[0]?.department).toEqual(departments[0]);
    expect(tree.byDepartment[0]?.children).toHaveLength(9);
    expect(flatten(matchingBranches(tree.roots, "light"))).toEqual(["member:cap", "member:Artist", "member:Local"]);
    expect(matchingBranches(tree.roots, "missing")).toHaveLength(0);
  });

  it("has no hidden departments or invented leads, drops missing and excluded users, never follows a loop", () => {
    const tree = teamGraph({ ...directory, members: [owner, { ...agent("Lead"), excluded: { at: 1, by: "cap" } },
      agent("Anna", "Beth"), agent("Beth", "Anna"), agent("Local", "Lead"), agent("Hidden")] }, contacts, departments);
    expect(flatten(tree.roots).sort()).toEqual(["member:Anna", "member:Beth", "member:Local", "member:cap"]);
    expect(tree.byDepartment[0]?.department?.leadId).toBeUndefined();
    expect(tree.roots.find((r) => r.person?.id === "Local")?.link).toBeUndefined();
  });

  it("groups members by the saved name or ID, preserving an unassigned person and an empty department", () => {
    const one = { ...agent("Anna"), department: "Engineering" };
    const free = { ...agent("3D"), department: undefined };
    const tree = teamGraph({ ...directory, members: [owner, one, agent("Beth"), free] }, contacts, [...departments, { id: "art", name: "Art" }]);
    expect(tree.byDepartment.map((n) => n.children.length)).toEqual([2, 0, 1]);
    expect(tree.byDepartment[2]?.children[0]?.person?.name).toBe("3D");
  });

  it("keeps a department named in another case in one branch", () => {
    const tree = teamGraph({ ...directory, members: [owner, { ...agent("Anna"), department: "учет" }] }, contacts, [{ id: "acc", name: "Учёт" }]);
    expect(tree.departments.map((d) => d.id)).toEqual(["acc"]);
    expect(tree.byDepartment[0]?.children).toHaveLength(1);
  });

  it("marks a reviewer only on the member who holds that duty", () => {
    const teamDirectory = { ...directory, members: [owner, { ...agent("Lead"), skills: ["eng-architecture-check"] }, agent("Artist")] };
    expect(teamGraph(teamDirectory, contacts).people.get("Artist")?.reviewer).toBeFalsy();
    const own = { ...agent("Artist"), customSkills: [{ id: "Eng-Architecture-Check", label: "Own", instruction: "" }] };
    expect(teamGraph({ ...directory, members: [owner, own] }, contacts).people.get("Artist")?.reviewer).toBe(true);
    const html = renderToStaticMarkup(<LocaleProvider initial="en">
      {createElement(TeamMap, { teamDirectory, contacts, motion: false, close: vi.fn() })}
    </LocaleProvider>);
    expect(html.match(/Architecture reviewer/g)).toHaveLength(1);
  });

  it("wears the sign of work for those in a turn alone, not for whoever merely has a task", () => {
    const html = (atWork: string[]) => renderToStaticMarkup(<LocaleProvider initial="en">
      <AtWork.Provider value={new Map(atWork.map((id) => [id, undefined]))}>
        {createElement(TeamMap, { teamDirectory: directory, contacts, motion: false, close: vi.fn() })}
      </AtWork.Provider>
    </LocaleProvider>);
    expect(html([])).toContain("Light pass");
    expect(html([])).not.toMatch(/data-work-sign|data-working/);
    const busy = html(["Local", "Anna"]);
    expect(busy.match(/data-work-sign/g)).toHaveLength(2);
    expect(busy).toContain("Working on: Light pass");
    expect(busy).toContain(">Working<");
  });

  it("exposes no instructions, account identifiers, edit forms or crew actions in any language", () => {
    const teamDirectory = { ...directory, members: directory.members.map((p) => ({ ...p, prompt: "private text" })) };
    for (const initial of ["ru", "en", "pt-BR"] as const) {
      const html = renderToStaticMarkup(<LocaleProvider initial={initial}>
        {createElement(TeamMap, { teamDirectory, contacts, motion: false, close: vi.fn() })}
      </LocaleProvider>);
      expect(html).not.toMatch(/<dialog|role="dialog"|aria-modal="true"/);
      expect(html).toContain('data-size="large"');
      expect(html).toContain("Light pass");
      expect(html).toContain("Ivan");
      expect(html).not.toMatch(/private text|<form|<textarea|<a href/);
      expect(html.match(/data-kind="agent"/g)).toHaveLength(9);
      expect(html).toContain('data-motion="false"');
    }
  });
});
