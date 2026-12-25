import { describe, expect, it } from "vitest";
import type { Directory } from "@contract";
import { teamDepartmentsOf, teamDirectoryOf } from "./teamMap";
import preview from "./preview.tsx?raw";

const directory: Directory = {
  members: [
    {
      id: "mira",
      name: "Mira",
      role: "First officer",
      kind: "agent",
      subscriptionId: "sub-1",
      machineId: "m-1",
      department: "Bridge",
      skills: ["plan"],
      prompt: "PRIVATE PROMPT",
      customSkills: [{ id: "c1", label: "Secret skill", instruction: "PRIVATE INSTRUCTION" }],
    },
    { id: "kai", name: "Kai", role: "Engineer", kind: "agent", managerId: "mira", prompt: "ALSO PRIVATE" },
    { id: "cap", name: "Captain", role: "Owner", kind: "human" },
  ],
  subscriptions: [{ id: "sub-1", name: "Work", provider: "anthropic", ownerId: "cap", enabled: true }],
  machines: [{ id: "m-1", name: "Laptop", platform: "linux", online: true }],
};

describe("F92: the data for the captain's 2D team map", () => {
  it("projects members, subscriptions and managerId links without private instructions or prompts", () => {
    const team = teamDirectoryOf(directory);
    const text = JSON.stringify(team);
    for (const secret of ["PRIVATE PROMPT", "PRIVATE INSTRUCTION", "ALSO PRIVATE", "Secret skill"]) expect(text).not.toContain(secret);
    for (const member of team.members) {
      expect(member).not.toHaveProperty("prompt");
      expect(member).not.toHaveProperty("customSkills");
    }
    expect(team.members.map((m) => [m.id, m.managerId])).toEqual([["mira", undefined], ["kai", "mira"], ["cap", undefined]]);
    expect(team.members[0]).toMatchObject({ subscriptionId: "sub-1", machineId: "m-1", department: "Bridge", kind: "agent" });
    expect(team.members[0]!.skills).toEqual(["plan", "c1"]);
    expect(team.subscriptions).toEqual(directory.subscriptions);
    expect(team.machines).toEqual(directory.machines);
  });

  it("keeps only id, name and leadId of the departments already loaded", () => {
    const loaded = [
      { id: "d1", name: "Bridge", purpose: "steer", leadId: "mira", queue: [{ title: "x" }], permissions: { secret: true } },
      { id: "d2", name: "Engine", purpose: "power" },
    ];
    expect(teamDepartmentsOf(loaded)).toEqual([{ id: "d1", name: "Bridge", leadId: "mira" }, { id: "d2", name: "Engine" }]);
  });

  it("asks for the departments once: the map reuses the list the host already loads", () => {
    expect(preview.match(/fetchDepartments\(/g)).toHaveLength(1);
    expect(preview).not.toMatch(/api\([^)]*departments/);
  });

  it("hands the map data to Bridge: the public directory and the departments from that one request", () => {
    const bridge = preview.slice(preview.indexOf("<Bridge"), preview.indexOf("onCrewHold="));
    expect(bridge).toContain("teamDirectory={teamDirectory}");
    expect(bridge).toContain("teamDepartments={teamDepartments}");
    expect(preview).toMatch(/const teamDirectory = useMemo\(\(\) => teamDirectoryOf\(directory\), \[directory\]\)/);
    expect(preview).toMatch(/const teamDepartments = useMemo\(\(\) => teamDepartmentsOf\(departments\), \[departments\]\)/);
    expect(preview).toMatch(/setDepartments\(state\.departments\)/);
  });
});
