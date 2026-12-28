import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider, type Language } from "#locale";
import type { WorkChatProps } from "../ui/web";
import { marker, type MediaFile, type MediaPorts } from "../ui/web/attachments";
import { Dialog } from "../ui/web/WorkChatDialog";
import { answered, DeliveryNotes, type FileDelivery } from "../ui/web/deliveryNotes";
import { hostPorts } from "../ui/web/workChatPorts";
import type { GroupMessages } from "@contract";
import { ChatStore, type Messages } from "../ui/web/workChatState";

const contacts: WorkChatProps["contacts"] = {
  mira: { name: "Mira Vale", role: "First officer", online: true, subscription: "Codex", image: "/faces/mira.png" },
  ada: { name: "Ada", role: "Engineer", online: true, subscription: "Claude" },
};
const groups: NonNullable<WorkChatProps["groups"]> = { ops: { name: "Ops", members: ["mira", "ada"] }, crew: { name: "Lounge", members: ["mira", "ada"] } };

const file = (n: number, type: string, name: string): MediaFile => ({ id: String(n).repeat(32), name, type, size: 2048 });
const photo = file(1, "image/png", "cat.png");
const clip = file(2, "video/mp4", "clip.mp4");
const voice = file(3, "audio/webm", "voice.webm");
const doc = file(4, "application/pdf", "plan.pdf");

const media: MediaPorts = {
  upload: vi.fn(),
  remove: vi.fn(),
  url: (thread, id) => "/api/m/" + encodeURIComponent(thread) + "/" + id,
};

function host(over: Partial<WorkChatProps> = {}): WorkChatProps {
  return {
    contacts,
    groups,
    onSelectThread: vi.fn(),
    paused: false,
    groupPaused: false,
    onTerminal: vi.fn(),
    onProfile: vi.fn(),
    onConnect: vi.fn(),
    loadConversation: vi.fn(async (): Promise<Messages> => []),
    onSend: vi.fn(async () => ""),
    loadGroup: vi.fn(async (): Promise<GroupMessages> => []),
    onSendGroup: vi.fn(async (): Promise<GroupMessages> => []),
    media,
    ...over,
  };
}

const flush = () => new Promise((r) => setTimeout(r, 0));

async function render(
  p: WorkChatProps,
  open: { kind: "direct" | "group"; id: string },
  language: Language = "en",
  notes?: DeliveryNotes,
) {
  const store = new ChatStore(hostPorts(() => p));
  store.open(open.kind + ":" + open.id);
  await flush();
  return renderToStaticMarkup(
    <LocaleProvider initial={language}>
      <Dialog {...p} open={open} store={store} notes={notes} onBack={vi.fn()} />
    </LocaleProvider>,
  );
}

test.each([
  { kind: "direct", id: "ada" },
  { kind: "group", id: "ops" },
  { kind: "group", id: "crew" },
] as const)("the illustration appears only in the loaded empty thread ($id)", async (open) => {
  const p = host();
  const load = vi.fn(async () => []);
  const store = new ChatStore({ load, send: async () => [], paused: () => false });
  const key = open.kind + ":" + open.id;
  const show = () => renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <Dialog {...p} open={open} store={store} onBack={vi.fn()} />
    </LocaleProvider>,
  );
  await store.load(key);
  expect(show()).toMatch(/<figure[^>]*><img [^>]*alt=""[^>]*><figcaption>Напишите первое сообщение\.<\/figcaption>/);
  load.mockRejectedValueOnce(new Error("offline"));
  const refresh = store.load(key);
  expect(show()).not.toContain("<figure");
  await refresh;
  // What was read stays, and the lost line to the server is said once, above the chat.
  expect(show()).not.toContain("Переписка не загрузилась.");
  expect(show()).toContain("<figure");
  await store.load(key);
  store.draft(key, "Привет!");
  await store.send(key);
  expect(show()).toContain("Привет!");
  expect(show()).not.toContain("<figure");
});

test("your letter shows its picture, video, sound and file in place, and never the raw marker", async () => {
  const body = ["Here", marker(photo), marker(clip), marker(voice), marker(doc)].join("\n");
  const out = await render(host({ loadConversation: async () => [{ who: "me", body }] }), { kind: "direct", id: "mira" });
  expect(out).not.toContain("[[hh-file");
  expect(out).toContain('<img src="/api/m/direct%3Amira/' + photo.id + '" alt="cat.png"');
  expect(out).toMatch(/<video[^>]*src="\/api\/m\/direct%3Amira\/2{32}#t=0\.001"/);
  expect(out).toMatch(/<audio[^>]*src="\/api\/m\/direct%3Amira\/3{32}"/);
  expect(out).toMatch(/<a[^>]*href="\/api\/m\/direct%3Amira\/4{32}"[^>]*download="plan.pdf"/);
  expect(out).not.toMatch(/<(iframe|object|embed)/);
});

test.each([
  { kind: "direct", id: "mira", line: { who: "mira" } },
  { kind: "group", id: "crew", line: { who: "agent", agentId: "ada" } },
  { kind: "group", id: "ops", line: { who: "person", personId: "p1", name: "Anna" } },
] as const)("a file of another's line in $kind $id is shown as your own, with no word on its delivery", async ({ kind, id, line }) => {
  const thread = kind + ":" + id;
  const notes = new DeliveryNotes(async () => ({ cli: "codex", outcome: "received" }));
  notes.answered(thread, [doc.id]);
  await flush();
  const lines = [{ ...line, body: "Look\n" + marker(doc) }];
  const load = async () => lines as never;
  const out = await render(host({ loadConversation: load, loadGroup: load }), { kind, id }, "en", notes);
  expect(out).not.toContain("[[hh-file");
  expect(out).toContain("Look");
  expect(out).toContain('href="/api/m/' + encodeURIComponent(thread) + "/" + doc.id + '" download="plan.pdf"');
  expect(out).not.toContain("data-outcome");
});

test("an agent's line has its portrait beside it, and yours has none", async () => {
  const out = await render(
    host({
      loadConversation: async () => [
        { who: "me", body: "Hi" },
        { who: "mira", body: "Hello" },
      ],
    }),
    { kind: "direct", id: "mira" },
  );
  const rows = out.match(/data-who="(me|mira)"/g) ?? [];
  expect(rows.length).toBeGreaterThan(0);
  expect(out).toMatch(/background-image:url\(&quot;\/faces\/mira.png&quot;\)[\s\S]*Hello/);
  expect(out.match(/\/faces\/mira.png/g)).toHaveLength(2);
});

test("direct chat, department and crew lounge offer the clip and mic when media is available", async () => {
  for (const open of [{ kind: "direct", id: "mira" }, { kind: "group", id: "ops" }, { kind: "group", id: "crew" }] as const) {
    const out = await render(host(), open);
    if (open.id === "crew") {
      expect(out).toContain("<textarea");
      expect(out).toContain("@Ada");
    }
    expect(out).toContain('aria-label="Attach a photo, video or file"');
    expect(out).toContain('aria-label="Record a voice message"');
    expect(out).toMatch(/<input[^>]*type="file"[^>]*multiple/);
    const without = await render(host({ media: undefined }), open);
    expect(without).not.toContain("Attach a photo");
    expect(without).not.toContain("Record a voice message");
  }
});

test("the microphone stands in the arrow's place while there is nothing to send, and only there", async () => {
  const empty = await render(host(), { kind: "direct", id: "mira" });
  expect(empty.match(/aria-label="Record a voice message"/g)).toHaveLength(1);
  expect(empty).not.toContain('aria-label="Send"');
  expect(empty.indexOf("<textarea")).toBeLessThan(empty.indexOf('aria-label="Record a voice message"'));
  const without = await render(host({ media: undefined }), { kind: "direct", id: "mira" });
  expect(without).toContain('aria-label="Send"');
});

test("the host keeps files out of a group it has not confirmed, and the others still have them", async () => {
  const filesIn = (key: { kind: string; id: string }) => !(key.kind === "group" && key.id === "ops");
  const closed = await render(host({ filesIn }), { kind: "group", id: "ops" });
  expect(closed).not.toContain("Attach a photo");
  expect(closed).not.toContain("Record a voice message");
  expect(await render(host({ filesIn }), { kind: "direct", id: "mira" })).toContain("Attach a photo");
});

test("your line in a group shows its files in place under the group's thread, and never the raw marker", async () => {
  const body = ["For all", marker(photo), marker(clip), marker(voice), marker(doc)].join("\n");
  const out = await render(host({ loadGroup: async () => [{ who: "me", body }] }), { kind: "group", id: "ops" });
  expect(out).not.toContain("[[hh-file");
  expect(out).toContain('<img src="/api/m/group%3Aops/' + photo.id + '" alt="cat.png"');
  expect(out).toMatch(/<video[^>]*src="\/api\/m\/group%3Aops\/2{32}#t=0\.001"/);
  expect(out).toContain('href="/api/m/group%3Aops/' + doc.id + '" download="plan.pdf"');
  expect(out).toMatch(/<audio[^>]*src="\/api\/m\/group%3Aops\/3{32}"/);
});

test("the composer speaks the interface language", async () => {
  const out = await render(host(), { kind: "direct", id: "mira" }, "ru");
  expect(out).toContain("Прикрепить фото, видео или файл");
  expect(out).toContain("Записать голосовое");
});

test("the host can keep files out of a dialog whose replies do not go through inbox, like the officer's", async () => {
  const filesIn = (key: { kind: string; id: string }) => key.id !== "mira";
  const officer = await render(host({ filesIn }), { kind: "direct", id: "mira" });
  expect(officer).not.toContain("Attach a photo");
  expect(officer).not.toContain("Record a voice message");
  const ada = await render(host({ filesIn }), { kind: "direct", id: "ada" });
  expect(ada).toContain("Attach a photo");
});

test("a letter is answered once a line not of yours follows it", () => {
  const lines = [{ who: "me" }, { who: "me" }, { who: "mira" }, { who: "me" }];
  expect([0, 1, 2, 3].map((i) => answered(lines, i))).toEqual([true, true, false, false]);
});

test("each sent file is asked about once, and only an answer the server gave is kept", async () => {
  const told: Record<string, FileDelivery | null> = { [photo.id]: { cli: "codex", outcome: "received" }, [voice.id]: null };
  const ask = vi.fn(async (_thread: string, id: string) => {
    if (id === doc.id) throw new Error("offline");
    return told[id] ?? null;
  });
  const notes = new DeliveryNotes(ask);
  const heard = vi.fn();
  notes.subscribe(heard);
  notes.answered("direct:mira", [photo.id, voice.id, doc.id]);
  notes.answered("direct:mira", [photo.id, voice.id, doc.id]);
  await flush();
  expect(ask).toHaveBeenCalledTimes(3);
  expect(notes.get("direct:mira", photo.id)).toEqual({ cli: "codex", outcome: "received" });
  expect(notes.get("direct:mira", voice.id)).toBeUndefined();
  expect(notes.get("direct:mira", doc.id)).toBeUndefined();
  expect(notes.get("direct:ada", photo.id)).toBeUndefined();
  expect(heard).toHaveBeenCalledTimes(1);
});

test("under each sent file a plain line names the CLI and what it made of the file", async () => {
  const outcomes: Record<string, FileDelivery> = {
    [photo.id]: { cli: "antigravity", outcome: "received" },
    [voice.id]: { cli: "antigravity", outcome: "voice_file" },
    [doc.id]: { cli: "codex", outcome: "not_delivered" },
  };
  const notes = new DeliveryNotes(async (_thread, id) => outcomes[id] ?? null);
  notes.answered("direct:mira", [photo.id, voice.id, doc.id]);
  await flush();
  const body = ["Here", marker(photo), marker(voice), marker(doc)].join("\n");
  const p = host({ loadConversation: async () => [{ who: "me", body }, { who: "mira", body: "Got it" }] });
  const en = await render(p, { kind: "direct", id: "mira" }, "en", notes);
  expect(en).toContain(">Antigravity: cat.png received</small>");
  expect(en).toContain(">Antigravity: voice voice.webm sent as a file, no speech recognition</small>");
  expect(en).toContain(">Codex: plan.pdf not delivered</small>");
  expect(en).toMatch(/role="status" data-outcome="not_delivered"/);
  const ru = await render(p, { kind: "direct", id: "mira" }, "ru", notes);
  expect(ru).toContain(">Antigravity: голос voice.webm передан файлом, распознавания нет</small>");
  expect(ru).toContain(">Codex: plan.pdf не передан</small>");
  // Without the outcome nothing is claimed.
  const quiet = await render(p, { kind: "direct", id: "mira" }, "en");
  expect(quiet).not.toContain('role="status" data-outcome');
});

test("a letter to an agent without a subscription says why and keeps the text", async () => {
  const p = host({ onSend: vi.fn(async () => Promise.reject(Object.assign(Error(), { code: "noSubscription" }))) });
  const store = new ChatStore(hostPorts(() => p));
  store.open("direct:ada");
  await flush();
  store.draft("direct:ada", "Ship it");
  await store.send("direct:ada");
  const html = renderToStaticMarkup(
    <LocaleProvider initial="ru">
      <Dialog {...p} store={store} open={{ kind: "direct", id: "ada" }} onBack={vi.fn()} />
    </LocaleProvider>,
  );
  expect(html).toContain('role="alert">Подключите подписку в разделе «Команда».</p>');
  expect(html).toContain(">Ship it</textarea>");
});

test("a group counts what it names: the agents", async () => {
  expect(await render(host(), { kind: "group", id: "ops" }, "ru")).toContain("<small>2 агента: Mira Vale, Ada</small>");
});

test("where there is no message field the empty chat does not ask for a first message", async () => {
  const shown = await render(host({ closed: true }), { kind: "direct", id: "mira" });
  expect(shown).toMatch(/<figure[^>]*><img [^>]*><\/figure>/);
});
