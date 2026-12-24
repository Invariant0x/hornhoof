import { describe, expect, it, vi } from "vitest";
import { createPlanDepartments } from "../ui/web/plan";

describe("the departments of the approved plan", () => {
  const stale = Object.assign(new Error("stale"), { code: "revision_conflict" });
  const planned = [
    { name: "Research", purpose: "Find out", leadId: "scout", taskIds: ["t1"] },
    { name: "Build", purpose: "Make it", taskIds: ["t2"] },
  ];
  const ports = (create: (revision: number, department: { name: string }) => Promise<unknown>) => {
    let revision = 0;
    return { fetch: vi.fn(async () => ({ revision: ++revision })), create: vi.fn(create) };
  };

  it("creates each with reuse, its lead when there is one, and no orders", async () => {
    const io = ports(async () => ({}));
    await createPlanDepartments(planned, io);
    expect(io.create.mock.calls).toEqual([
      [1, { name: "Research", purpose: "Find out", leadId: "scout", reuse: true }],
      [2, { name: "Build", purpose: "Make it", reuse: true }],
    ]);
  });

  it("reads again and tries once more after a stale revision, and only once", async () => {
    let conflicts = 1;
    const io = ports(async () => (conflicts-- > 0 ? Promise.reject(stale) : {}));
    await createPlanDepartments(planned.slice(0, 1), io);
    expect(io.create.mock.calls.map(([revision]) => revision)).toEqual([1, 2]);
    const always = ports(async () => Promise.reject(stale));
    await expect(createPlanDepartments(planned.slice(0, 1), always)).rejects.toBe(stale);
    expect(always.create).toHaveBeenCalledTimes(2);
  });

  it("another refusal is not repeated, the other departments are still set up, and it is told", async () => {
    const refused = new Error("unavailable");
    const io = ports(async (_revision, department) => (department.name === "Research" ? Promise.reject(refused) : {}));
    await expect(createPlanDepartments(planned, io)).rejects.toBe(refused);
    expect(io.create.mock.calls.map(([, d]) => d.name)).toEqual(["Research", "Build"]);
  });
});
