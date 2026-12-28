import { renderToStaticMarkup } from "react-dom/server";
import { LocaleProvider } from "#locale";
import View, { Panel, savedForm } from "../ui/web/view";
import Goals from "../ui/web/Goals";
import Graph from "../ui/web/Graph";
import { Due } from "../ui/web/TaskParts";
import TaskRun, { wholeHtmlDocument } from "../ui/web/TaskRun";
import { TaskFileList, attachToTask } from "../ui/web/TaskFiles";
import type { Directory, WorkItem } from "@contract";
import { expect, test, vi } from "vitest";
import {
  allowedStatuses,
  availableAgents,
  clean,
  directoryIndex,
  dueState,
  formatDueOn,
  isDueOn,
  localToday,
  progressOf,
  replaceItem,
  TaskError,
  unassigned,
  visibleRows,
  watchLocalDay,
  workloads,
} from "../ui/web/model";

const team: Directory = {
  members: [
    { id: "a", name: "Анна", kind: "human", role: "Редактор" },
    { id: "b", name: "Марс", kind: "agent", role: "Аналитик", subscriptionId: "s" },
  ],
  subscriptions: [{ id: "s", name: "Смена", ownerId: "b", provider: "Local", enabled: true }],
  machines: [],
};
const task: WorkItem = {
  id: "work",
  title: "Проверка отчёта",
  detail: "Глава два",
  status: "active",
  ownerIds: ["a", "b"],
};
test("combines assignment, participant subscription, status and multiword search", () => {
  const items = [task, { ...task, id: "later", ownerIds: ["b"] }];
  const view = visibleRows(items, directoryIndex(team, items), {
    ...clean,
    owner: "a",
    subscription: "s",
    status: "active",
    query: "отчета марс два",
  });
  expect(view.map((r) => r.item.id)).toEqual(["work"]);
  expect(directoryIndex(team, items).current.get("b")).toHaveLength(2);
});
test("one subscription on two computers is one choice of the filter and takes the agents of both", () => {
  const sub = team.subscriptions[0]!;
  const twice: Directory = {
    ...team,
    members: team.members.map((m) => (m.id === "b" ? { ...m, subscriptionId: "s2" } : m)),
    subscriptions: [{ ...sub, group: "g" }, { ...sub, id: "s2", group: "g" }],
  };
  const items = [{ ...task, ownerIds: ["b"] }];
  const index = directoryIndex(twice, items);
  const filters = { ...clean, subscription: "s" };
  expect(visibleRows(items, index, filters)).toHaveLength(1);
  // A hundred done tasks left the board: the number stays and is found.
  expect(visibleRows(items, index, { ...clean, query: "#101" }, "en", 100)[0]?.no).toBe("#101");
  expect(workloads([], index, filters).map((g) => g.id)).toContain("b");
});
test("assigning changes only the executors and adds no task", () => {
  const draft = { ...task, title: "Changed", status: "done" as const, ownerIds: ["b", "b"] };
  expect(replaceItem([task], draft, true)).toEqual([{ ...task, ownerIds: ["b"] }]);
  expect(() => replaceItem([], draft, true)).toThrow();
});
test("a new project task can wait only with an explanation", () => {
  const draft = { ...task, status: "blocked" as const };
  expect(() => replaceItem([], draft, false)).toThrow();
  expect(replaceItem([], { ...draft, reason: " Доступ " }, false)[0]?.reason).toBe("Доступ");
});

test("current work comes first and completed tasks stay in the history", () => {
  const items: WorkItem[] = [
    { ...task, id: "next", status: "pending", ownerIds: ["a"] },
    { ...task, id: "old", status: "done", ownerIds: ["a"] },
    { ...task, id: "active", ownerIds: ["b"] },
  ];
  const index = directoryIndex(team, items);
  const groups = workloads(visibleRows(items, index, clean), index, clean);
  expect(groups.map((g) => g.id)).toEqual(["b", "a"]);
  expect(groups[0]?.now.map((row) => row.item.id)).toEqual(["active"]);
  expect(groups[1]?.next.map((row) => row.item.id)).toEqual(["next"]);
  expect(groups[1]?.now).toHaveLength(0);
});
test("an owner filter includes shared tasks even for a secondary participant", () => {
  const index = directoryIndex(team, [task]);
  expect(visibleRows([task], index, { ...clean, owner: "b" })).toHaveLength(1);
});

test("a new workspace starts with one creation action even without a goal", () => {
  const first = renderToStaticMarkup(<View onSave={async () => true} />);
  expect(first).toContain("No tasks yet");
  expect(first.match(/data-tone="primary"/g)).toHaveLength(1);
  expect(first).toContain("Goals");
  expect(first).toContain("New task");
  expect(first).not.toMatch(/aria-haspopup="listbox"|type="search"/i);
  const [created] = replaceItem([], { ...task, ownerIds: [] }, false);
  expect(created?.title).toBe(task.title);
  // A board that saves nothing is read only.
  expect(renderToStaticMarkup(<View />)).not.toContain("New task");
});
test("localizes controls and status search without translating task text", () => {
  for (const [language, cta, board, query] of [
    ["en", "New task", "Board", "in progress"],
    ["ru", "Новая задача", "Доска", "в работе"],
    ["pt-BR", "Nova tarefa", "Quadro", "em curso"],
  ] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <View items={[task]} onSave={async () => true} />
      </LocaleProvider>,
    );
    expect(html).toContain(cta);
    expect(html).toContain(board);
    expect(html).toContain(task.title);
    expect(
      visibleRows([task], directoryIndex(team, [task]), { ...clean, query }, language),
    ).toHaveLength(1);
  }
});

const linked: Directory = {
  ...team,
  machines: [{ id: "local", name: "Home", online: true, platform: "Docker" }],
  subscriptions: team.subscriptions.map((c) => ({
    ...c,
    provider: "ChatGPT",
    machineId: "local",
    profileId: "main",
  })),
};

test("execution requires an assigned agent with a connected profile on an online machine", () => {
  const eligible = (dir: Directory, work: WorkItem = task) =>
    availableAgents(work, directoryIndex(dir, [work])).map((m) => m.id);
  expect(eligible(linked)).toEqual(["b"]);
  expect(eligible(linked, { ...task, ownerIds: ["a"] })).toEqual([]);
  expect(
    eligible({ ...linked, subscriptions: linked.subscriptions.map((s) => ({ ...s, enabled: false })) }),
  ).toEqual([]);
  expect(
    eligible({ ...linked, machines: linked.machines.map((m) => ({ ...m, online: false })) }),
  ).toEqual([]);
  expect(
    eligible({
      ...linked,
      subscriptions: linked.subscriptions.map((s) => ({ ...s, profileId: undefined })),
    }),
  ).toEqual([]);
  expect(eligible(linked, { ...task, status: "done" })).toEqual([]);
  expect(eligible(linked, { ...task, status: "blocked" })).toEqual([]);
});

test("results stay attached on completion; the editor cannot create or overwrite one", () => {
  const output = { text: "Summary", at: 1800000000000, agentId: "b" };
  const updated = { ...task, output };
  expect(replaceItem([], updated, false)[0]?.output).toBeUndefined();
  expect(replaceItem([updated], { ...task, status: "done" }, false)[0]?.output).toEqual(output);
  const stale = { ...updated, output: { ...output, text: "Old" } };
  expect(replaceItem([updated], stale, false)[0]?.output).toEqual(output);
});

test("renders a choice, a safe attributed result, and a single explicit repeat action", () => {
  const item = {
    ...task,
    ownerIds: ["a", "b", "c"],
    output: { text: "<script>\nline 2", at: 1800000000000, agentId: "b" },
  };
  const dir = {
    ...linked,
    members: [...linked.members, { ...linked.members[1]!, id: "c", name: "Vera" }],
  };
  const index = directoryIndex(dir, [item]);
  const props = {
    item,
    index,
    run: () => {
      throw Error("must not run on render");
    },
  };
  const html = renderToStaticMarkup(<TaskRun {...props} />);
  expect(html).toContain("Run again with");
  expect(html).toContain("Марс");
  // Two agents could run it: there is a choice between them.
  expect(html).toContain('aria-haspopup="listbox"');
  expect(html).toContain("<time");
  expect(html).toContain("&lt;script&gt;");
  expect(html).not.toContain("<script>");
  expect(renderToStaticMarkup(<TaskRun {...props} paused />)).toMatch(/<button[^>]*disabled/);
  expect(renderToStaticMarkup(<TaskRun {...props} runningTask="work" />)).not.toContain("Run again");
  // Without the right to run it, only the download is left.
  expect(renderToStaticMarkup(<TaskRun {...props} run={undefined} />).match(/<button/g)).toHaveLength(1);
});

test("TaskRun localizes meeting, phone and download actions with authorization and pause guards", () => {
  const saved: WorkItem = {
    ...task,
    output: { text: "<!doctype html><html><body><script>1</script></body></html>", at: 1800000000000, agentId: "b" },
  };
  const index = directoryIndex(linked, [saved]);
  const forbid = () => {
    throw Error("must not invoke on render");
  };
  for (const [language, discuss, phone, download] of [
    ["en", "Discuss with the team", "To phone", "Download"],
    ["ru", "Обсудить с командой", "На телефон", "Скачать"],
    ["pt-BR", "Discutir com a equipe", "Para o celular", "Baixar"],
  ] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <TaskRun item={saved} index={index} onMeeting={forbid} onSendToPhone={forbid} />
      </LocaleProvider>,
    );
    expect(html).toContain(discuss);
    expect(html).toContain(phone);
    expect(html).toContain(download);
    expect(html).toContain("&lt;script&gt;1&lt;/script&gt;");
    expect(html).not.toContain("<script>");
    expect(html).not.toContain("<iframe");
  }
  const pausedHtml = renderToStaticMarkup(
    <TaskRun item={saved} index={index} paused onMeeting={forbid} onSendToPhone={forbid} />,
  );
  expect(pausedHtml).toMatch(/<button[^>]*disabled[^>]*>[^<]*<svg[\s\S]*Discuss with the team/);
  const blank = { ...task, output: { text: "   ", at: 1800000000000, agentId: "b" } };
  const withoutSaved = renderToStaticMarkup(
    <TaskRun item={blank} index={index} onMeeting={forbid} onSendToPhone={forbid} />,
  );
  expect(withoutSaved).toContain("Discuss with the team");
  expect(withoutSaved).not.toContain("To phone");
  expect(withoutSaved).not.toContain("Download");
  const unauthorized = renderToStaticMarkup(<TaskRun item={saved} index={index} />);
  expect(unauthorized).not.toContain("Discuss with the team");
  expect(unauthorized).not.toContain("To phone");
  expect(unauthorized).toContain("Download");
});

test("wholeHtmlDocument accepts only one complete HTML document and rejects fragments or prose", () => {
  expect(wholeHtmlDocument("<!doctype html><html><body>ok</body></html>")).toBe(
    "<!doctype html><html><body>ok</body></html>",
  );
  expect(wholeHtmlDocument("```html\n<html><body>ok</body></html>\n```")).toBe(
    "<html><body>ok</body></html>",
  );
  expect(wholeHtmlDocument("<script>alert(1)</script>")).toBeNull();
  expect(wholeHtmlDocument("Summary:\n<html><body>ok</body></html>")).toBeNull();
  expect(wholeHtmlDocument("```html\n<html>a</html>\n```\n```html\n<html>b</html>\n```")).toBeNull();
});

test("staff without a subscription remain assignable and filterable without unlocking execution", () => {
  const unsubscribed: Directory = {
    members: [
      { id: "h", name: "Олег", kind: "human", role: "Дизайнер" },
      { id: "ag", name: "Нова", kind: "agent", role: "" },
    ],
    subscriptions: [],
    machines: [],
  };
  const [assigned] = replaceItem([], { ...task, ownerIds: ["h", "ag"] }, false);
  expect(assigned?.ownerIds).toEqual(["h", "ag"]);
  const index = directoryIndex(unsubscribed, [assigned!]);
  expect(visibleRows([assigned!], index, { ...clean, subscription: unassigned })).toHaveLength(1);
  expect(workloads(visibleRows([assigned!], index, clean), index, clean).map((g) => g.id)).toEqual([
    "h",
    "ag",
  ]);
  expect(availableAgents(assigned!, index)).toEqual([]);
  const runHtml = renderToStaticMarkup(<TaskRun item={{ ...assigned!, status: "pending" }} index={index} run={async () => true} />);
  expect(runHtml).toContain("connect an assigned agent");
});

test("board uses shared CutFrame/Button without adding navigation tabs", () => {
  const html = renderToStaticMarkup(
    <View
      directory={linked}
      items={[task]}
      onSave={async () => true}
      onMeeting={() => {}}
      onSendToPhone={() => {}}
    />,
  );
  expect(html.match(/aria-pressed="/g)).toHaveLength(5);
  expect(html).toMatch(/<article class="[^"]*frame[^"]*card/);
  expect(html).toMatch(/data-tone="primary"/);
});

test("isDueOn validates canonical real YYYY-MM-DD dates from 0001 to 9999 only", () => {
  for (const valid of ["0001-01-01", "0004-02-29", "2000-02-29", "2024-02-29", "9999-12-31"]) {
    expect(isDueOn(valid), valid).toBe(true);
  }
  for (const bad of [
    "",
    "0000-01-01",
    "0100-02-29",
    "2023-02-29",
    "2100-02-29",
    "2024-13-01",
    "2024-00-10",
    "2024-01-00",
    "2024-04-31",
    "2024-1-01",
    " 2024-01-01",
    "2024-01-01 ",
    "2024-01-01T00:00:00Z",
    "10000-01-01",
    "２０２４-01-01",
    20240101,
    null,
    undefined,
    {},
  ]) {
    expect(isDueOn(bad), String(bad)).toBe(false);
  }
});

test("due dates use inclusive local day without UTC off-by-one and update at local midnight", () => {
  const lateLocal = new Date(2026, 11, 16, 23, 59, 0, 0);
  expect(localToday(lateLocal)).toBe("2026-12-16");
  expect(dueState({ dueOn: "2026-12-15", status: "pending" }, "2026-12-16")).toBe("overdue");
  expect(dueState({ dueOn: "2026-12-16", status: "pending" }, "2026-12-16")).toBe("today");
  expect(dueState({ dueOn: "2026-12-17", status: "active" }, "2026-12-16")).toBe("scheduled");
  expect(dueState({ dueOn: "2026-12-15", status: "done" }, "2026-12-16")).toBe("scheduled");
  expect(dueState({ dueOn: "2026-12-15", status: "cancelled" }, "2026-12-16")).toBe("scheduled");
  expect(dueState({ status: "pending" }, "2026-12-16")).toBeNull();

  expect(formatDueOn("2024-02-29", "en", "2026-12-16")).toContain("29");
  expect(formatDueOn("2024-02-29", "ru", "2026-12-16")).toContain("29");
  expect(formatDueOn("2024-02-29", "pt-BR", "2026-12-16")).toContain("29");

  vi.useFakeTimers();
  try {
    vi.setSystemTime(new Date(2026, 11, 16, 23, 59, 58, 0));
    const seen: string[] = [];
    const stop = watchLocalDay((day) => seen.push(day));
    expect(dueState({ dueOn: "2026-12-16", status: "pending" }, localToday())).toBe("today");
    vi.advanceTimersByTime(1999);
    expect(seen).toEqual([]);
    vi.advanceTimersByTime(1);
    expect(seen).toEqual(["2026-12-17"]);
    expect(dueState({ dueOn: "2026-12-16", status: "pending" }, seen[0]!)).toBe("overdue");
    vi.advanceTimersByTime(24 * 60 * 60 * 1000);
    expect(seen).toEqual(["2026-12-17", "2026-12-18"]);
    stop();
    vi.advanceTimersByTime(24 * 60 * 60 * 1000);
    expect(seen).toEqual(["2026-12-17", "2026-12-18"]);
  } finally {
    vi.useRealTimers();
  }
});

test("replaceItem preserves legacy tasks without dueOn, sets, clears and validates dueOn", () => {
  const legacy: WorkItem = { ...task, status: "pending" };
  const [kept] = replaceItem([legacy], { ...legacy, title: "Updated" }, false);
  expect(kept?.dueOn).toBeUndefined();
  expect("dueOn" in kept!).toBe(false);

  const [scheduled] = replaceItem([legacy], { ...legacy, dueOn: "2026-12-20" }, false);
  expect(scheduled?.dueOn).toBe("2026-12-20");

  const [reassigned] = replaceItem([scheduled!], { ...scheduled!, ownerIds: ["a"] }, true);
  expect(reassigned?.dueOn).toBe("2026-12-20");

  const [cleared] = replaceItem([scheduled!], { ...scheduled!, dueOn: "" }, false);
  expect(cleared?.dueOn).toBeUndefined();
  expect("dueOn" in cleared!).toBe(false);

  for (const bad of ["2023-02-29", " 2026-12-20", "0000-01-01"]) {
    expect(() => replaceItem([legacy], { ...legacy, dueOn: bad }, false)).toThrow(TaskError);
  }
  expect(() =>
    replaceItem([legacy], { ...legacy, dueOn: 20261220 as unknown as string }, false),
  ).toThrow(TaskError);
});

test("the captain cancels any saved task, with a result too, and it reopens only to the queue", () => {
  const pending: WorkItem = { ...task, id: "p", status: "pending", dueOn: "2026-12-20" };
  const blocked: WorkItem = { ...task, id: "bl", status: "blocked", reason: "API" };
  const withOutput: WorkItem = {
    ...pending,
    id: "out",
    output: { text: "Done draft", agentId: "b", at: 1800000000000 },
  };
  const done: WorkItem = { ...task, id: "d", status: "done" };

  expect(allowedStatuses(undefined)).not.toContain("cancelled");
  expect(() => replaceItem([], { ...pending, status: "cancelled" }, false)).toThrow(TaskError);
  for (const saved of [pending, blocked, withOutput, task, done]) {
    const [gone] = replaceItem([saved], { ...saved, status: "cancelled" }, false);
    expect(gone?.status).toBe("cancelled");
    expect(gone?.output).toEqual(saved.output);
  }

  const [cancelledPending] = replaceItem([pending], { ...pending, status: "cancelled" }, false);
  expect(cancelledPending?.status).toBe("cancelled");
  expect(cancelledPending?.dueOn).toBe("2026-12-20");

  const [cancelledBlocked] = replaceItem([blocked], { ...blocked, status: "cancelled" }, false);
  expect(cancelledBlocked?.status).toBe("cancelled");
  expect(cancelledBlocked?.reason).toBeUndefined();

  expect(allowedStatuses(cancelledPending)).toEqual(["cancelled", "pending"]);
  // A member is offered only what the server takes.
  expect(allowedStatuses(pending, false)).toContain("cancelled");
  for (const saved of [withOutput, task, done]) expect(allowedStatuses(saved, false)).not.toContain("cancelled");
  expect(allowedStatuses({ ...withOutput, status: "cancelled" }, false)).toEqual(["cancelled"]);
  const [editedCancelled] = replaceItem(
    [cancelledPending!],
    { ...cancelledPending!, title: "Archived note" },
    false,
  );
  expect(editedCancelled?.status).toBe("cancelled");
  expect(editedCancelled?.title).toBe("Archived note");

  const [reopened] = replaceItem(
    [cancelledPending!],
    { ...cancelledPending!, status: "pending" },
    false,
  );
  expect(reopened?.status).toBe("pending");

  for (const forbidden of ["active", "blocked", "done"] as const) {
    expect(() =>
      replaceItem(
        [cancelledPending!],
        { ...cancelledPending!, status: forbidden, reason: "Why" },
        false,
      ),
    ).toThrow(TaskError);
  }
});

test("cancelled tasks are excluded from execution, workloads and progress counters including goals tree", () => {
  const items: WorkItem[] = [
    { ...task, id: "t1", goalId: "g1", status: "done", ownerIds: ["a"] },
    { ...task, id: "t2", goalId: "g1", status: "cancelled", ownerIds: ["b"], dueOn: "2020-01-01" },
    { ...task, id: "t3", goalId: "g2", status: "cancelled", ownerIds: [] },
    { ...task, id: "t4", status: "pending", ownerIds: ["a"], dueOn: "2020-01-01" },
  ];
  expect(progressOf(items)).toEqual({ done: 1, total: 2 });

  const index = directoryIndex(linked, items);
  expect(availableAgents(items[1]!, index)).toEqual([]);
  const runHtml = renderToStaticMarkup(<TaskRun item={items[1]!} index={index} run={async () => true} />);
  expect(runHtml).not.toContain("Run with");
  expect(runHtml).not.toContain("connect an assigned agent");

  const rows = visibleRows(items, index, clean);
  const groups = workloads(rows, index, clean);
  expect(groups.map((g) => g.id)).toEqual(["a", "b"]);
  expect(groups.find((g) => g.id === "b")?.now).toHaveLength(0);
  expect(groups.find((g) => g.id === "b")?.next).toHaveLength(0);
  expect(groups.some((g) => g.id === unassigned)).toBe(false);

  const boardHtml = renderToStaticMarkup(
    <View directory={linked} items={items} goal="Launch" onSave={async () => true} />,
  );
  expect(boardHtml).toContain("Completed 1 of 2");
  expect(boardHtml.match(/<section class="[^"]*column[^"]*"/g)).toHaveLength(4);
  expect(boardHtml).toContain("Cancelled");
  expect(boardHtml).toContain('data-due="overdue"');

  const noCancelledHtml = renderToStaticMarkup(
    <View directory={linked} items={[items[0]!, items[3]!]} goal="Launch" onSave={async () => true} />,
  );
  expect(noCancelledHtml.match(/<section class="[^"]*column[^"]*"/g)).toHaveLength(4);
  expect(noCancelledHtml).not.toContain("cancelledBar");

  const pausedBoardHtml = renderToStaticMarkup(
    <View directory={linked} items={items} goal="Launch" paused onSave={async () => true} />,
  );
  expect(pausedBoardHtml).toContain('aria-label="Paused"');
  expect(pausedBoardHtml).toContain('data-due="overdue"');

  const goalsHtml = renderToStaticMarkup(
    <Goals
      goal="Launch"
      subgoals={[
        { id: "g1", title: "Alpha", reason: "Ship first" },
        { id: "g2", title: "Dropped", reason: "No longer needed" },
      ]}
      rows={rows}
      past={{ g2: 4 }}
      open={() => {}}
    />,
  );
  // Four done tasks of the second have left the board: they count there and in the whole.
  expect(goalsHtml).toContain("5 / 6");
  expect(goalsHtml).toContain("4 / 4");
  expect(goalsHtml).toContain("1 / 1");
  expect(goalsHtml).toContain('data-finished="true"');
  expect(goalsHtml).toContain("Cancelled");
});

test("Due and cancelled status localize cleanly across en, ru and pt-BR", () => {
  const overdueTask: WorkItem = { ...task, id: "od", status: "pending", dueOn: "2026-12-15" };
  const todayTask: WorkItem = { ...task, id: "td", status: "active", dueOn: "2026-12-16" };
  const cancelledTask: WorkItem = { ...task, id: "cn", status: "cancelled", dueOn: "2026-12-15" };
  const items = [overdueTask, todayTask, cancelledTask];
  const index = directoryIndex(team, items);

  for (const [language, cancelledLabel, overdueLabel, todayLabel, dueLabel] of [
    ["en", "Cancelled", "Overdue", "Due today", "Due date"],
    ["ru", "Отменено", "Просрочено", "Срок сегодня", "Срок"],
    ["pt-BR", "Cancelada", "Em atraso", "Vence hoje", "Prazo"],
  ] as const) {
    expect(visibleRows(items, index, { ...clean, status: "cancelled" }, language)).toHaveLength(1);
    expect(
      visibleRows(items, index, { ...clean, query: cancelledLabel }, language).map((r) => r.item.id),
    ).toEqual(["cn"]);

    const overdueHtml = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Due item={overdueTask} today="2026-12-16" detailed />
      </LocaleProvider>,
    );
    expect(overdueHtml).toContain(dueLabel);
    expect(overdueHtml).toContain(overdueLabel);
    expect(overdueHtml).toContain('dateTime="2026-12-15"');
    expect(overdueHtml).toContain('data-due="overdue"');

    const todayHtml = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Due item={todayTask} today="2026-12-16" />
      </LocaleProvider>,
    );
    expect(todayHtml).toContain(todayLabel);
    expect(todayHtml).toContain('data-due="today"');

    const cancelledDueHtml = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <Due item={cancelledTask} today="2026-12-16" detailed />
      </LocaleProvider>,
    );
    expect(cancelledDueHtml).toContain('data-due="scheduled"');
    expect(cancelledDueHtml).not.toContain(overdueLabel);
  }
});

test("a task handed off after an exclusion shows its own status and who left, in three languages", () => {
  const handed: WorkItem = {
    ...task,
    id: "handed",
    status: "handed-off",
    ownerIds: [],
    output: { text: "draft", agentId: "b", at: 1 },
    handoff: { from: "b", to: "a", at: 5, letter: "handoff:b:handed" },
  };
  for (const [language, label, from] of [
    ["en", "Handed to first officer", "Excluded assignee:"],
    ["ru", "Передана старпому", "Исключённый исполнитель:"],
    ["pt-BR", "Entregue ao imediato", "Responsável excluído:"],
  ] as const) {
    const html = renderToStaticMarkup(
      <LocaleProvider initial={language}>
        <View items={[task, handed]} directory={team} onSave={async () => true} />
      </LocaleProvider>,
    );
    expect(html).toContain(label);
    expect(html).toContain(`${from} Марс`);
    expect(html).toContain('data-wide="true"');
  }
  const plain = renderToStaticMarkup(
    <LocaleProvider initial="en">
      <View items={[task]} directory={team} onSave={async () => true} />
    </LocaleProvider>,
  );
  expect(plain).toContain('data-wide="false"');
  expect(plain).not.toContain('data-status="handed-off"');
  expect(allowedStatuses(handed)).toEqual(["handed-off", "pending", "active", "blocked", "done", "cancelled"]);
  expect(
    visibleRows([handed], directoryIndex(team, [handed]), { ...clean, status: "handed-off" }),
  ).toHaveLength(1);
});

test("the address of a task opens its card", () => {
  const html = (openId?: string) =>
    renderToStaticMarkup(
      <LocaleProvider>
        <View directory={team} items={[task]} openId={openId} />
      </LocaleProvider>,
    );
  expect(html("work")).toContain("<dialog ");
  expect(html()).not.toContain("<dialog ");
});

test("the card shows the task's files: given first, pictures and sound in place, everything downloads", () => {
  const html = (files: React.ComponentProps<typeof TaskFileList>["files"]) =>
    renderToStaticMarkup(
      <LocaleProvider initial="en">
        <TaskFileList taskId="t1" files={files} />
      </LocaleProvider>,
    );
  expect(html([])).toBe("");
  const id = (n: string) => n.repeat(32);
  const shown = html([
    { id: id("a"), name: "brief.pdf", type: "application/pdf", size: 2048, from: "used" },
    { id: id("b"), name: "cover.png", type: "image/png", size: 4096, from: "made" },
    { id: id("c"), name: "song.mp3", type: "audio/mpeg", size: 3 * 1024 * 1024, from: "made" },
  ]);
  expect(shown.indexOf("cover.png")).toBeLessThan(shown.indexOf("brief.pdf"));
  expect(shown).toContain(`<img src="/api/shared/message-media/meeting%3Atask%2Ft1/media/${id("b")}"`);
  expect(shown).toContain("<audio");
  for (const name of ["brief.pdf", "cover.png", "song.mp3"]) expect(shown).toContain(`download="${name}"`);
  expect(shown).toContain("3.0 MB");
  expect(shown.match(/<small>Used<\/small>/g)).toHaveLength(1);
});

test("a file put on a task is uploaded to its conversation and then kept", async () => {
  const id = "d".repeat(32);
  const calls: string[] = [];
  vi.stubGlobal("fetch", async (path: string, init: RequestInit) => {
    calls.push(init.method + " " + path);
    return path.endsWith("/keep")
      ? new Response(null, { status: 204 })
      : Response.json({ id, name: "a.txt", type: "text/plain", size: 1 }, { status: 201 });
  });
  await attachToTask("t1", new File(["a"], "a.txt", { type: "text/plain" }));
  vi.unstubAllGlobals();
  const at = "/api/shared/message-media/meeting%3Atask%2Ft1/media";
  expect(calls).toEqual(["POST " + at, `POST ${at}/${id}/keep`]);
});

const graphProps = (subgoals: string[], items: WorkItem[]) => ({
  goal: "Магазин",
  subgoals: subgoals.map((id) => ({ id, title: "Ветка " + id, reason: "r" })),
  rows: visibleRows(items, directoryIndex(team, items), clean),
  open: () => {},
  toGoals: () => {},
});
const graph = (subgoals: string[], items: WorkItem[]) => renderToStaticMarkup(<Graph {...graphProps(subgoals, items)} />);
const node = (id: string, more: Partial<WorkItem> = {}): WorkItem => ({ ...task, id, title: "Дело " + id, goalId: "g1", status: "pending", ...more });

test("the graph opens with the goal and its sub-goals; a task with no sub-goal hangs under the goal", () => {
  const html = graph(["g1", "g2"], [node("1", { status: "done" }), node("2"), node("3", { goalId: undefined })]);
  expect(html).toContain("Ветка g1");
  expect(html).toContain("<b>1<i>/2</i></b>");
  expect(html).not.toContain("Дело 1");
  expect(html).toContain("Дело 3");
});

test("an only sub-goal is open, and a link is drawn when both of its tasks are on the screen", () => {
  const plain = graph(["g1"], [node("1"), node("2")]);
  expect(plain).toContain("Дело 2");
  expect(plain).not.toContain("<polygon");
  expect(graph(["g1"], [node("1"), node("2", { after: ["1", "gone"] })]).match(/<polygon/g)).toHaveLength(1);
  // The sub-goal of the other task is closed: no line out of nowhere.
  expect(graph(["g1", "g2"], [node("1"), node("2", { goalId: undefined, after: ["1"] })])).not.toContain("<polygon");
});

test("a task named twice is linked once, and a task is not linked to itself", () => {
  const html = graph(["g1"], [node("1"), node("2", { after: ["1"] }), node("3", { after: ["1", "1", "2", "3"] })]);
  expect(html.match(/<polygon/g)).toHaveLength(3);
});

test("after a drag with the mouse its click is taken, a click from the keyboard is not", () => {
  let canvas!: ReturnType<typeof Graph>;
  const Probe = () => (canvas = Graph(graphProps(["g1"], [node("1")])));
  renderToStaticMarkup(<Probe />);
  canvas.props.onPointerDown!({} as never);
  canvas.props.onPointerMove!({
    pointerType: "mouse", buttons: 1, movementX: 20, movementY: 0, pointerId: 1,
    currentTarget: { setPointerCapture: () => {}, scrollBy: () => {} },
  } as never);
  const click = (detail: number) => {
    const stopPropagation = vi.fn();
    canvas.props.onClickCapture!({ detail, stopPropagation } as never);
    return stopPropagation.mock.calls.length;
  };
  expect(click(1)).toBe(1);
  expect(click(0)).toBe(0);
});

test("tasks that follow each other round are all still shown", () => {
  const html = graph(["g1"], [node("1", { after: ["2"] }), node("2", { after: ["1"] })]);
  expect(html).toContain("Дело 1");
  expect(html).toContain("Дело 2");
});

test("a long chain, each task after the two before it, is laid out at once", () => {
  const chain = Array.from({ length: 60 }, (_, i) => node(`t${i}`, { after: [`t${i - 2}`, `t${i - 1}`] }));
  // One line to the task before and one more to the task before that.
  expect(graph(["g1"], chain).match(/<polygon/g)).toHaveLength(59 + 58);
});

test("only the captain names who answers for a task not added yet: the server takes it from nobody else", () => {
  const mine = { ...task, ownerIds: ["a"] };
  const card = (owner: boolean) =>
    renderToStaticMarkup(
      <Panel
        item={mine}
        today="2026-12-21"
        subgoals={[]}
        index={directoryIndex(team, [mine])}
        draft
        assignOnly={false}
        canWrite
        owner={owner}
        viewer="a"
        close={() => undefined}
        save={() => undefined}
        accept={() => undefined}
      />,
    ).includes("Answers for it");
  expect([card(false), card(true)]).toEqual([false, true]);
});

test("someone put out of the crew is offered for no task, and can be taken off the one they have", () => {
  const gone = { id: "g", name: "Ушедший", kind: "human" as const, role: "Редактор", excluded: { at: 1, by: "captain" } };
  const crew: Directory = { ...team, members: [...team.members, gone] };
  const card = (ownerIds: string[]) => {
    const mine = { ...task, ownerIds };
    return renderToStaticMarkup(
      <Panel
        item={mine}
        today="2026-12-21"
        subgoals={[]}
        index={directoryIndex(crew, [mine])}
        draft
        assignOnly={false}
        canWrite
        owner
        viewer="captain"
        close={() => undefined}
        save={() => undefined}
        accept={() => undefined}
      />,
    ).split("Ушедший").length - 1;
  };
  expect(card(["a"])).toBe(0);
  expect(card(["g"])).toBeGreaterThan(0);
});

test("a task an agent is at offers no run by hand; queued or waiting for review it does", () => {
  const items: WorkItem[] = [{ ...task, id: "t1", status: "pending", ownerIds: ["b"] }];
  const card = (item: WorkItem) =>
    renderToStaticMarkup(<TaskRun item={item} index={directoryIndex(linked, items)} run={async () => true} />);
  const output = { text: "Report ready", agentId: "b", at: 1 };
  expect(card(items[0]!)).toContain("Run with");
  expect(card({ ...items[0]!, status: "active" })).not.toContain("Run with");
  expect(card({ ...items[0]!, status: "active" })).not.toContain("connect an assigned agent");
  expect(card({ ...items[0]!, status: "active", output, remark: "Again" })).not.toContain("Run again with");
  expect(card({ ...items[0]!, status: "active", output })).toContain("Run again with");
});

test("the card gives a reason of waiting only to a task that waits", () => {
  const card = (status: WorkItem["status"]) => {
    const items: WorkItem[] = [{ ...task, ownerIds: ["b"], status, reason: "Own reason" }];
    return renderToStaticMarkup(
      <Panel item={items[0]!} subgoals={[]} today="2026-12-27" index={directoryIndex(linked, items)} assignOnly={false} draft={false} canWrite owner viewer="captain"
        close={() => undefined} save={() => undefined} accept={() => undefined} />,
    );
  };
  const caption = (status: WorkItem["status"]) => card(status).includes("</b>Own reason</div>");
  expect(caption("blocked")).toBe(true);
  expect(caption("pending")).toBe(true);
  for (const status of ["active", "done"] as const) {
    expect(card(status)).toContain(">Own reason</div>");
    expect(caption(status)).toBe(false);
  }
});

test("a result nobody can accept now says why, over the words of where the task was left", () => {
  const output = { text: "Report ready", agentId: "b", at: 1 };
  const item: WorkItem = { ...task, status: "active", ownerIds: ["b"], output, reason: "Handed in" };
  const card = renderToStaticMarkup(
    <Panel item={item} subgoals={[]} today="2026-12-27" index={directoryIndex(linked, [item], (id) => (id ? undefined : "Threshold reached"))}
      assignOnly={false} draft={false} canWrite owner viewer="captain" close={() => undefined} save={() => undefined} accept={() => undefined} />,
  );
  expect(card).toContain("Threshold reached");
  expect(card).not.toContain("Handed in");
});

test("an open task says why its agent cannot be asked; a finished one and a reason of its own do not", () => {
  const card = (row: Partial<WorkItem>) =>
    renderToStaticMarkup(
      <View
        directory={linked}
        items={[{ ...task, status: "pending", ownerIds: ["b"], ...row }]}
        onSave={async () => true}
        waiting={() => "Threshold reached"}
      />,
    );
  expect(card({})).toContain("Threshold reached");
  expect(card({ reason: "Own reason" })).not.toContain("Threshold reached");
  expect(card({ status: "done" })).not.toContain("Threshold reached");
});

test("the form counts only who is on the list and saves an open task without whoever left", () => {
  const item: WorkItem = { ...task, ownerIds: ["a", "gone", "hired"] };
  const index = directoryIndex({ ...team, hiring: [{ person: { id: "hired" } }] } as unknown as Directory, [item]);
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <Panel {...({ item, today: "2026-01-01", subgoals: [], index, canWrite: true, owner: true, assignOnly: true, close: vi.fn(), save: vi.fn(), accept: vi.fn() } as unknown as Parameters<typeof Panel>[0])} />
    </LocaleProvider>,
  );
  expect(html).toContain("Исполнители · 1");
  expect(savedForm(item, item, index).ownerIds).toEqual(["a", "hired"]);
  expect(savedForm({ ...item, status: "done" }, item, index).ownerIds).toEqual(item.ownerIds);
});

test("a finished task names whoever did it and left the crew; an open one has nobody", () => {
  const work = (status: WorkItem["status"]): WorkItem => ({
    ...task,
    status,
    ownerIds: ["gone"],
    output: { text: "Signed", agentId: "gone", at: 1800000000000, name: "Ольга" },
  });
  const board = (item: WorkItem) => renderToStaticMarkup(<View directory={team} items={[item]} onSave={async () => true} />);
  expect(board(work("done"))).toContain("Ольга");
  expect(board(work("pending"))).not.toContain("Ольга");
});
