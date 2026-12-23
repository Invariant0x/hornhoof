import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider, type Language } from "#locale";
import { WorkChat, type WorkChatProps } from "../ui/web";
import { workChatCopy } from "../ui/web/workChatCopy";

const contacts: WorkChatProps["contacts"] = {
  mira: { name: "Mira Vale", role: "First officer", online: true, subscription: "Codex", task: "Plan the release" },
  ada: { name: "Ada", role: "Engineer", online: false, subscription: "Claude" },
};

function props(over: Partial<WorkChatProps> = {}): WorkChatProps {
  return {
    contacts,
    selectedId: "mira",
    onSelect: vi.fn(),
    paused: false,
    onTerminal: vi.fn(),
    onProfile: vi.fn(),
    onMeeting: vi.fn(),
    onConnect: vi.fn(),
    loadConversation: vi.fn(async () => []),
    onSend: vi.fn(async () => ""),
    ...over,
  };
}

function html(p: WorkChatProps, language: Language = "en") {
  return renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <WorkChat {...p} />
    </LocaleProvider>,
  );
}

test("the list shows only the given agents, marks the selected one and offers to connect without a meeting button", () => {
  const out = html(props());
  expect(out).toContain("Mira Vale");
  expect(out).toContain("Ada");
  expect(out.match(/aria-current="true"/g)).toHaveLength(1);
  expect(out).toMatch(/aria-current="true"[^>]*>[\s\S]*?Mira Vale/);
  expect(out).not.toContain("Add Ada to a meeting");
  expect(out).not.toContain("Meeting");
  expect(out).toContain("Connect an agent");
  expect(out).toContain("MV");
});

test("the dialog head shows the real name and status, and compact terminal and profile buttons", () => {
  const out = html(props());
  expect(out).toContain("Online");
  expect(out).toContain("Plan the release");
  expect(out).toContain("Codex");
  expect(out).toContain('aria-label="Terminal"');
  expect(out).toContain('aria-label="Profile"');
  const offline = html(props({ selectedId: "ada" }));
  expect(offline).toContain("Offline");
});

test("F76: the chat offers to remove its agent, the first officer too, and only to one who may", () => {
  const remove = `aria-label="${workChatCopy.en.exclude}"`;
  expect(html(props({ onExclude: vi.fn() }))).toContain(remove);
  expect(html(props({ onExclude: vi.fn(), selectedId: "ada" }))).toContain(remove);
  expect(html(props())).not.toContain(remove);
});

test("a meeting given by the host replaces the personal dialog on the right", () => {
  const out = html(props({ meeting: <div id="team-log-meeting">TeamLog</div> }));
  expect(out).toContain('id="team-log-meeting"');
  expect(out).not.toContain('aria-label="Terminal"');
  expect(out).not.toContain("<textarea");
  // The meeting has its own way back: the chat adds no second one.
  expect(out).not.toContain(">Back<");
});

test("extra actions stand before the message field", () => {
  const out = html(props({ actions: <button id="officer-action">Officer</button> }));
  expect(out.indexOf('id="officer-action"')).toBeGreaterThan(-1);
  expect(out.indexOf('id="officer-action"')).toBeLessThan(out.indexOf("<textarea"));
});

test("while paused the message field and Send are off and the reason is said", () => {
  const out = html(props({ paused: true }), "ru");
  expect(out).toContain("Работа на паузе: сообщения не отправляются.");
  expect(out).toMatch(/<textarea[^>]*disabled/);
});

test("nothing is invented: no lines before the conversation loaded, no agent without contacts", () => {
  const out = html(props());
  expect(out).toContain("Loading conversation…");
  expect(out).not.toMatch(/data-who=/);
  const none = html(props({ contacts: {}, selectedId: undefined }), "pt-BR");
  expect(none).toContain("Ainda não há agentes.");
  expect(none).toContain("Escolha um agente.");
});

test("every language has the same words", () => {
  const keys = Object.keys(workChatCopy.en).sort();
  for (const lang of ["ru", "pt-BR"] as const) expect(Object.keys(workChatCopy[lang]).sort()).toEqual(keys);
});

test("on a narrow screen the chat starts on the list and the dialog has a Back to it", () => {
  // The switch itself is a container query in workChat.module.css (vitest does not load CSS).
  const out = html(props());
  expect(out).toContain('data-pane="list"');
  expect(out.match(/aria-label="Back"/g)?.length).toBeGreaterThanOrEqual(1);
});
