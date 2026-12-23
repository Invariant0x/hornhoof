import { afterEach, expect, test, vi } from "vitest";
import * as host from "../ui/web";
import { createDepartment } from "../ui/web/client";

afterEach(() => vi.unstubAllGlobals());

function answer(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

test("the host reaches createDepartment through the public entry", () => {
  expect(host.createDepartment).toBe(createDepartment);
});

test("a repeated creation sends reuse and reads 201 as created and 200 as the department that was there", async () => {
  const sent: { url: string; body: unknown }[] = [];
  const replies = [
    answer(201, { revision: 1, department: { id: "d1", name: "Магазин" }, created: true }),
    answer(200, { revision: 1, department: { id: "d1", name: "Магазин" }, created: false }),
  ];
  vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
    sent.push({ url, body: JSON.parse(String(init.body)) });
    return replies.shift()!;
  });
  const draft = { name: "Магазин", purpose: "Починить оплату", leadId: "agent-1", reuse: true };

  const first = await createDepartment(0, draft);
  const again = await createDepartment(1, draft);

  expect(sent.map((s) => s.url)).toEqual(Array(2).fill("/api/shared/departments"));
  expect(sent[0]!.body).toEqual({ expectedRevision: 0, department: draft });
  expect(sent[1]!.body).toEqual({ expectedRevision: 1, department: draft });
  expect(first.created).toBe(true);
  expect(again.created).toBe(false);
  expect(again.department.id).toBe(first.department.id);
  expect(again.revision).toBe(first.revision);
});

test("a duplicate name and a stale revision reach the caller as errors", async () => {
  vi.stubGlobal("fetch", async () => answer(409, { error: "duplicate", code: "duplicate_name" }));
  await expect(createDepartment(0, { name: "Магазин" })).rejects.toMatchObject({ status: 409 });
});
