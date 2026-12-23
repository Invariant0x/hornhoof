import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import type { Directory, WorkItem } from "@contract";
import { directoryIndex } from "../ui/web/model";
import TaskRun from "../ui/web/TaskRun";

const directory: Directory = {
  members: [{ id: "dev", name: "Dev", kind: "agent", role: "Engineer", subscriptionId: "s1" }],
  subscriptions: [
    { id: "s1", name: "A", ownerId: "captain", provider: "Claude", profileId: "p1", machineId: "m1", enabled: true },
  ],
  machines: [{ id: "m1", name: "Host", platform: "linux", online: true }],
};

const done: WorkItem = {
  id: "t1",
  title: "Fix the footer",
  detail: "",
  ownerIds: ["dev"],
  status: "active",
  output: { agentId: "dev", text: "Draft", at: 1000 },
};

const card = (item: WorkItem) =>
  renderToStaticMarkup(<TaskRun item={item} index={directoryIndex(directory, [item])} run={() => undefined} />);

test("an ordinary task with a result can be returned with a remark; a development task cannot", () => {
  expect(card(done)).toContain("<textarea");
  expect(card(done)).toContain("Return");
  expect(card({ ...done, output: undefined })).not.toContain("<textarea");
  expect(card({ ...done, repository: { departmentId: "d", repositoryId: "r" } })).not.toContain("<textarea");
});
