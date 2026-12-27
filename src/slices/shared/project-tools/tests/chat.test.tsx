import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { LocaleProvider } from "#locale";
import {
  formatProjectToolOutcome,
  isDirectCaptainModuleRequest,
  parseProjectToolAction,
  projectToolInitiativePrompt,
  projectToolPrompt,
  resolveProjectToolTarget,
  shouldAutoActivateProposal,
} from "../ui/web/chat";
import type { ProjectTool } from "../ui/web/client";
import { ProjectToolProposalDialog } from "../ui/web/ProposalDialog";
import { formatModuleOutput } from "../ui/web/result";
import { copy } from "../ui/web/copy";
import { ToolCard } from "../ui/web/ToolCard";

const sampleProposalJson = (extra: Record<string, unknown> = {}) =>
  JSON.stringify({
    action: "project_tool",
    mode: "create",
    name: "Release tracker",
    kind: "dashboard",
    purpose: "Show release readiness",
    inputs: ["tasks"],
    permissions: ["read:tasks", "web:read"],
    verificationHint: "Check counts",
    source: "return { summary: 'ok', rows: [{ label: 'ready', value: 1 }] };",
    answer: "Prepared a sandbox draft.",
    ...extra,
  });

test("projectToolPrompt is compact (<=780 chars), shows real await SDK without .then(), and valid JSON without pipes", () => {
  const prompt = projectToolPrompt();
  expect(prompt.length).toBeLessThanOrEqual(780);
  expect(prompt).toContain("project_tool");
  expect(prompt).toContain("web.text");
  expect(prompt).toContain("web.json");
  expect(prompt).toContain("web:read");
  expect(prompt).toContain(".then()");
  expect(prompt).toContain("name");
  expect(prompt).toContain("source");
  expect(prompt).not.toContain("rfc-editor");
  expect(prompt).not.toContain("Время чтения");
  const jsonLine = prompt.split("\n").find((line) => line.startsWith('{"action":"project_tool"'));
  expect(jsonLine).toBeDefined();
  expect(jsonLine).not.toContain("|");
  const parsedExample = JSON.parse(jsonLine!);
  expect(parsedExample.action).toBe("project_tool");
  expect(parsedExample.mode).toBeUndefined();
  expect(parsedExample.toolId).toBeUndefined();
  expect(parsedExample.source).toContain("const data = await web.json(");
  expect(parsedExample.source).not.toContain(".then");
  expect(parsedExample.source).toContain("label");
  expect(parsedExample.answer).not.toMatch(/^(?:Готово|Done|Pronto)\b/i);
  expect(parseProjectToolAction(jsonLine!).matched).toBe(true);

  const withFailed = projectToolPrompt([
    {
      id: "rel",
      name: "Release",
      versions: [{ version: 2, lastTrial: { passed: false, checkedAt: 1, summary: "SyntaxError: bad await", rows: [], usedSources: [] } }],
    },
  ]);
  expect(withFailed).toContain("Release (v2 error: SyntaxError: bad await)");
});

test("projectToolInitiativePrompt is a single compact line without pseudo-JSON", () => {
  const line = projectToolInitiativePrompt();
  expect(line).not.toContain("\n");
  expect(line.length).toBeLessThanOrEqual(270);
  expect(line).not.toContain("{");
  expect(line).not.toContain("}");
  expect(line).toContain("action=project_tool");
  for (const key of ["name", "kind", "purpose", "inputs", "permissions", "verificationHint", "source", "answer"]) {
    expect(line, key).toContain(key);
  }
  expect(line).not.toContain("web.json");
});

test("formatProjectToolOutcome reports factual trial results and real errors across locales without model claims", () => {
  const realTrial = {
    passed: true,
    checkedAt: 1,
    summary: "ok",
    rows: [{ label: "Время чтения", value: "80 мин" }],
    usedSources: ["web"],
  };
  const typeErrTrial = {
    passed: false,
    checkedAt: 2,
    summary: "TypeError: not a function",
    rows: [],
    usedSources: ["web"],
  };

  for (const lang of ["en", "ru", "pt-BR"] as const) {
    const t = copy[lang];
    const activated = formatProjectToolOutcome(
      { kind: "activated", name: "Reader", version: 2, trial: realTrial },
      t,
    );
    expect(activated).toContain("Reader");
    expect(activated).toContain("v2");
    expect(activated).toContain("80 мин");
    expect(activated).not.toContain("999 мин");
    expect(activated).not.toMatch(/Готово|Done|Pronto/);

    const failed = formatProjectToolOutcome(
      { kind: "failed", name: "Reader", version: 3, trial: typeErrTrial },
      t,
    );
    expect(failed).toContain("TypeError: not a function");
    expect(failed).toContain(t.trialFixInChatHint);
    expect(failed).not.toMatch(/Готово|Done|Pronto/);

    const awaiting = formatProjectToolOutcome(
      { kind: "awaiting_confirmation", name: "Reader", version: 1, trial: realTrial },
      t,
    );
    expect(awaiting).toContain("80 мин");
    expect(awaiting).toContain("v1");
    expect(awaiting).not.toMatch(/Готово|Done|Pronto/);
  }
});

test("parseProjectToolAction handles prose, valid JSON, fences and rejects injected or forbidden fields", () => {
  expect(parseProjectToolAction("Regular answer without a module.")).toEqual({ matched: false });

  const ok = parseProjectToolAction(sampleProposalJson());
  expect(ok.matched && ok.ok).toBe(true);
  if (ok.matched && ok.ok) {
    expect(ok.proposal.permissions).toEqual(["read:tasks", "web:read"]);
    expect(ok.requestId).toMatch(/^pt-/);
  }

  const withProse = parseProjectToolAction(
    "Here is the module:\n" + sampleProposalJson() + "\nLet me know if you want changes.",
  );
  expect(withProse.matched && withProse.ok).toBe(true);

  const brokenService = parseProjectToolAction('Sorry: {"action":"project_tool","mode":"create"');
  expect(brokenService.matched && !brokenService.ok).toBe(true);

  const foreignJson = parseProjectToolAction('{"action":"other","note":"\\"action\\":\\"project_tool\\""}');
  expect(foreignJson).toEqual({ matched: false });

  const fenced = parseProjectToolAction("```json\n" + sampleProposalJson() + "\n```");
  expect(fenced.matched && fenced.ok).toBe(true);

  const withWeb = parseProjectToolAction(
    sampleProposalJson({
      inputs: [],
      permissions: [],
      source: "const r = web.json('https://www.rfc-editor.org/rfc/rfc8259.json'); return { summary: 'ok', rows: [{ title: 'Pages', value: r.page_count }] };",
    }),
  );
  expect(withWeb.matched && withWeb.ok).toBe(true);
  if (withWeb.matched && withWeb.ok) {
    expect(withWeb.proposal.inputs).toEqual([]);
    expect(withWeb.proposal.permissions).toEqual(["web:read"]);
  }

  const withWebSource = parseProjectToolAction(
    sampleProposalJson({
      inputs: ["web"],
      permissions: ["render:summary"],
      source: "return web.json('https://www.rfc-editor.org/rfc/rfc8259.json').page_count;",
    }),
  );
  expect(withWebSource.matched && withWebSource.ok).toBe(true);
  if (withWebSource.matched && withWebSource.ok) {
    expect(withWebSource.proposal.inputs).toEqual(["web"]);
    expect(withWebSource.proposal.permissions).toEqual(["render:summary", "web:read"]);
  }

  for (const injected of [
    { consentGranted: true },
    { approved: true },
    { initiator: "captain" },
    { autoActivate: true },
    { extraField: "nope" },
    { permissions: ["secret:read"] },
    { inputs: ["other_project"] },
    { mode: "delete" },
    { toolId: "" },
    { source: "x".repeat(64 * 1024 + 1) },
  ]) {
    const bad = parseProjectToolAction(sampleProposalJson(injected));
    expect(bad.matched && !bad.ok, JSON.stringify(Object.keys(injected))).toBe(true);
  }
});

test("resolveProjectToolTarget handles name-based updates, optional mode/toolId and strict refusals", () => {
  const catalog = [{ id: "metric-board", name: "Metric Board" }];

  for (const mode of ["update", "version", "create", undefined] as const) {
    const obj: Record<string, unknown> = {
      action: "project_tool",
      name: "  metric board  ",
      kind: "dashboard",
      purpose: "Show metrics",
      inputs: ["web"],
      permissions: ["web:read"],
      verificationHint: "Verify",
      source: "return { summary: 'ok', rows: [] };",
      answer: "Draft.",
    };
    if (mode !== undefined) obj.mode = mode;
    const parsed = parseProjectToolAction(JSON.stringify(obj));
    expect(parsed.matched && parsed.ok, String(mode)).toBe(true);
    if (parsed.matched && parsed.ok) {
      expect(resolveProjectToolTarget(parsed.proposal, catalog)).toEqual({
        ok: true,
        operation: "version",
        toolId: "metric-board",
      });
    }
  }

  expect(resolveProjectToolTarget({ name: "Brand New" }, catalog)).toEqual({
    ok: true,
    operation: "create",
  });
  expect(resolveProjectToolTarget({ mode: "update", name: "Missing" }, catalog)).toEqual({
    ok: false,
    reason: "not_found",
  });
  expect(resolveProjectToolTarget({ mode: "version", name: "Missing" }, catalog)).toEqual({
    ok: false,
    reason: "not_found",
  });
  expect(
    resolveProjectToolTarget({ toolId: "ghost", name: "Metric Board" }, catalog),
  ).toEqual({
    ok: false,
    reason: "unknown_id",
  });
  expect(
    resolveProjectToolTarget(
      { mode: "create", toolId: "metric-board", name: "Other Board" },
      catalog,
    ),
  ).toEqual({
    ok: false,
    reason: "conflicting_target",
  });
  expect(
    resolveProjectToolTarget(
      { toolId: "metric-board", name: "Other Board" },
      [...catalog, { id: "other-board", name: "Other Board" }],
    ),
  ).toEqual({
    ok: false,
    reason: "conflicting_target",
  });
  expect(
    resolveProjectToolTarget(
      { mode: "update", name: "Metric Board" },
      [...catalog, { id: "metric-board-2", name: "metric board" }],
    ),
  ).toEqual({
    ok: false,
    reason: "ambiguous_name",
  });
});

test("isDirectCaptainModuleRequest handles polite requests, existing tool refinements and avoids competing commands", () => {
  expect(
    isDirectCaptainModuleRequest(
      "Создай модуль «Время чтения» который читает https://www.rfc-editor.org/rfc/rfc8259.json и показывает page_count",
    ),
  ).toBe(true);
  expect(isDirectCaptainModuleRequest("Создай дашборд для отслеживания релизов")).toBe(true);
  expect(isDirectCaptainModuleRequest("Создай инструменты для релизов")).toBe(true);
  expect(isDirectCaptainModuleRequest("Можешь сделать модуль для сводки релизов?")).toBe(true);
  expect(isDirectCaptainModuleRequest("Build a tool to summarize results")).toBe(true);
  expect(isDirectCaptainModuleRequest("Build tools for releases")).toBe(true);
  for (const asked of ["Создайте инструмент для сводки", "Напишите скрипт", "Сделайте панель с дашбордами"]) {
    expect(isDirectCaptainModuleRequest(asked), asked).toBe(true);
  }
  expect(isDirectCaptainModuleRequest("Can you build a dashboard for tasks?")).toBe(true);
  expect(isDirectCaptainModuleRequest("Crie um painel de tarefas")).toBe(true);
  expect(isDirectCaptainModuleRequest("Pode criar um painel de tarefas?")).toBe(true);
  expect(isDirectCaptainModuleRequest("Стоит ли создать модуль?")).toBe(false);
  expect(isDirectCaptainModuleRequest("Should we create a module?")).toBe(false);
  expect(isDirectCaptainModuleRequest("Vale a pena criar um painel?")).toBe(false);
  expect(isDirectCaptainModuleRequest("How should we organize tasks?")).toBe(false);

  const existing = [{ id: "reading-time", name: "Время чтения" }];
  expect(isDirectCaptainModuleRequest("Измени «Время чтения»: умножай на 4", existing)).toBe(true);
  expect(isDirectCaptainModuleRequest("В «Времени чтения» добавь часы", existing)).toBe(true);
  expect(isDirectCaptainModuleRequest("Доработай его: добавь часы", existing)).toBe(true);
  expect(isDirectCaptainModuleRequest("Поправь: считай по 4", existing)).toBe(true);
  expect(isDirectCaptainModuleRequest("Исправь ошибку в коде", existing)).toBe(true);
  expect(isDirectCaptainModuleRequest("Убери await и используй label", existing)).toBe(true);
  expect(isDirectCaptainModuleRequest("Fix the syntax error", existing)).toBe(true);
  expect(isDirectCaptainModuleRequest("Добавь в сводку список результатов", existing)).toBe(false);
  expect(isDirectCaptainModuleRequest("Обнови обзор", existing)).toBe(false);
  expect(isDirectCaptainModuleRequest("Измени план", existing)).toBe(false);
  expect(isDirectCaptainModuleRequest("Собери встречу", existing)).toBe(false);
  expect(isDirectCaptainModuleRequest("Поставь таймер", existing)).toBe(false);
  expect(isDirectCaptainModuleRequest("Добавь Тео ежедневное поручение: в 9:00 проверять сборку", existing)).toBe(false);
  expect(isDirectCaptainModuleRequest("Как работает «Время чтения»?", existing)).toBe(false);

  // Negations and explanations/discussions must never auto-activate even with existing modules.
  const catalog = [{ id: "metric-board", name: "Metric Board" }];
  for (const phrase of [
    "Объясни модуль Metric Board",
    "Расскажи про Metric Board",
    "Обсудим, как сделать модуль",
    "Объясни, как создать модуль",
    "Зачем нужен Metric Board",
    "Не создавай модуль",
    "Не меняй Metric Board",
    "Не нужно делать модуль",
    "Без модуля",
    "Explain Metric Board",
    "Explain how to build a module",
    "Discuss whether we need a module",
    "Don't build a module",
    "Do not update Metric Board",
    "No need to create a module",
    "Explique o módulo Metric Board",
    "Não crie um módulo",
    "Não altere o Metric Board",
  ]) {
    expect(isDirectCaptainModuleRequest(phrase, catalog), phrase).toBe(false);
  }
  expect(isDirectCaptainModuleRequest("Создай модуль сводки", catalog)).toBe(true);
  expect(isDirectCaptainModuleRequest("Измени коэффициент на 4", catalog)).toBe(true);
  expect(isDirectCaptainModuleRequest("Обнови Metric Board: добавь часы", catalog)).toBe(true);
  expect(isDirectCaptainModuleRequest("Поправь: считай по 4", catalog)).toBe(true);

  expect(isDirectCaptainModuleRequest("Уберите в нём графу часов", catalog)).toBe(true);
  expect(isDirectCaptainModuleRequest("Check contest results", [{ id: "test", name: "Test" }])).toBe(false);
  expect(isDirectCaptainModuleRequest("Check address of stool")).toBe(false);
  expect(isDirectCaptainModuleRequest("Check credit of stool", catalog)).toBe(false);
});

test("shouldAutoActivateProposal enables direct captain auto-activation only when safe", () => {
  expect(
    shouldAutoActivateProposal("captain", false, undefined, {
      consentRequired: false,
      lastTrial: { passed: true },
    }),
  ).toBe(true);
  expect(
    shouldAutoActivateProposal("officer", false, undefined, {
      consentRequired: false,
      lastTrial: { passed: true },
    }),
  ).toBe(false);
  expect(
    shouldAutoActivateProposal("captain", false, undefined, {
      consentRequired: true,
      lastTrial: { passed: true },
    }),
  ).toBe(false);
  expect(
    shouldAutoActivateProposal("captain", true, undefined, {
      consentRequired: false,
      lastTrial: { passed: true },
    }),
  ).toBe(false);
  expect(
    shouldAutoActivateProposal("captain", false, "boom", {
      consentRequired: false,
      lastTrial: { passed: true },
    }),
  ).toBe(false);
  expect(
    shouldAutoActivateProposal("captain", false, undefined, {
      consentRequired: false,
      lastTrial: { passed: false },
    }),
  ).toBe(false);
});

test("formatModuleOutput handles rich rows, arbitrary JSON and keeps HTML safe as plain text", () => {
  const rich = formatModuleOutput({
    passed: true,
    checkedAt: 1,
    summary: "<b>Status</b>",
    rows: [{ label: "Done", value: "3" }],
    usedSources: ["tasks"],
    rawOutput: { summary: "<b>Status</b>", rows: [{ label: "Done", value: 3 }] },
  });
  expect(rich.summary).toBe("<b>Status</b>");
  expect(rich.rawJson).toBeUndefined();

  const raw = formatModuleOutput({
    passed: true,
    checkedAt: 2,
    summary: "JSON result",
    rows: [],
    usedSources: ["results"],
    rawOutput: { items: ["alpha", "beta"] },
  });
  expect(raw.rawJson).toContain('"alpha"');
});

test("ProposalDialog and ToolCard honor captain consentless JS activation vs officer consent across locales", () => {
  const captainJsTool: ProjectTool = {
    id: "web-mod",
    name: "Web digest",
    kind: "dashboard",
    activeVersion: null,
    grantedPermissions: [],
    createdAt: 1,
    updatedAt: 2,
    history: [],
    lastGoodResult: {
      passed: true,
      checkedAt: 1,
      summary: "Previous good",
      rows: [{ label: "OK", value: "1" }],
      usedSources: ["tasks"],
    },
    lastRunError: "Transient failure",
    versions: [
      {
        version: 1,
        createdAt: 1,
        createdBy: "captain",
        initiator: "captain",
        purpose: "Digest",
        inputs: ["tasks"],
        permissions: ["read:tasks", "web:read"],
        verificationHint: "Verify digest",
        sourceFile: "project-tools/web-mod/v1.json",
        sourceBytes: 120,
        sourceSha256: "abc123",
        status: "tested",
        consentRequired: false,
        lastTrial: {
          passed: true,
          checkedAt: 2,
          summary: "<script>alert(1)</script>",
          rows: [{ label: "Tasks", value: "2" }],
          usedSources: ["tasks"],
        },
      },
    ],
  };

  for (const lang of ["en", "ru", "pt-BR"] as const) {
    const dialogHtml = renderToStaticMarkup(
      <LocaleProvider initial={lang}>
        <ProjectToolProposalDialog
          proposal={{
            tool: captainJsTool,
            version: 1,
            initiator: "captain",
            answer: "Ready",
          }}
          paused={false}
          busy={false}
          onRetryTrial={() => {}}
          onActivate={() => {}}
          onReject={() => {}}
          onDismiss={() => {}}
        />
      </LocaleProvider>,
    );
    expect(dialogHtml).toContain(copy[lang].captainRequestBadge);
    expect(dialogHtml).toContain(copy[lang].noConsentNeeded);
    expect(dialogHtml).not.toContain(copy[lang].consentLabel);
    expect(dialogHtml).not.toContain("<script>");
    expect(dialogHtml).toContain("&lt;script&gt;");

    const officerTool: ProjectTool = {
      ...captainJsTool,
      versions: [{ ...captainJsTool.versions[0]!, initiator: "officer", consentRequired: true }],
    };
    const officerHtml = renderToStaticMarkup(
      <LocaleProvider initial={lang}>
        <ProjectToolProposalDialog
          proposal={{
            tool: officerTool,
            version: 1,
            initiator: "officer",
            answer: "Proposed",
          }}
          paused={false}
          busy={false}
          onRetryTrial={() => {}}
          onActivate={() => {}}
          onReject={() => {}}
          onDismiss={() => {}}
        />
      </LocaleProvider>,
    );
    expect(officerHtml).toContain(copy[lang].officerProposalBadge);
    expect(officerHtml).toContain(copy[lang].consentLabel);

    const cardHtml = renderToStaticMarkup(
      <LocaleProvider initial={lang}>
        <ToolCard
          tool={captainJsTool}
          revision={1}
          owner
          paused={false}
          busy={false}
          snapshot={{ goalTitle: "", subgoals: [], tasks: [] }}
          t={copy[lang]}
          run={async () => {}}
          apply={() => {}}
        />
      </LocaleProvider>,
    );
    expect(cardHtml).toContain(copy[lang].jsModuleBadge);
    expect(cardHtml).toContain(copy[lang].viewSource);
    expect(cardHtml).toContain(copy[lang].noConsentNeeded);
    expect(cardHtml).not.toContain(copy[lang].consentLabel);
  }


  // SyntaxError trial failure hides misleading trialBlocked and retryTrialBtn, and hides raw IDs.
  const brokenTool: ProjectTool = {
    ...captainJsTool,
    versions: [
      {
        ...captainJsTool.versions[0]!,
        permissions: ["read:tasks"],
        lastTrial: {
          passed: false,
          checkedAt: 3,
          summary: "SyntaxError: unexpected token 'await'",
          rows: [],
          usedSources: ["web"],
        },
      },
    ],
  };
  for (const lang of ["en", "ru", "pt-BR"] as const) {
    const brokenDialog = renderToStaticMarkup(
      <LocaleProvider initial={lang}>
        <ProjectToolProposalDialog
          proposal={{ tool: brokenTool, version: 1, initiator: "captain", answer: "Oops" }}
          paused={false}
          busy={false}
          onRetryTrial={() => {}}
          onActivate={() => {}}
          onReject={() => {}}
          onDismiss={() => {}}
        />
      </LocaleProvider>,
    );
    expect(brokenDialog).toContain("SyntaxError");
    expect(brokenDialog).toContain(copy[lang].trialFixInChatHint);
    expect(brokenDialog).not.toContain(copy[lang].retryTrialBtn);
    expect(brokenDialog).toContain(copy[lang].permWebRead);
    expect(brokenDialog).not.toContain("read:tasks");
    expect(brokenDialog).not.toContain("web:read");
  }
});
