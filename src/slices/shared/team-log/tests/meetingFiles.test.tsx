import { renderToStaticMarkup } from "react-dom/server";
import { expect, test, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { marker, type MediaFile, type MediaPorts } from "../ui/web/attachments";
import type { Line, Meeting, Person, Runtime } from "../ui/web/meeting";
import { meetingKey, meetingLetter, meetingStore } from "../ui/web/meetingFiles";
import { Transcript } from "../ui/web/Transcript";
import { Tray } from "../ui/web/WorkChatMedia";
import { deferred } from "./deferred";

const ref = (n: number, over: Partial<MediaFile> = {}): MediaFile => ({ id: String(n).repeat(32), name: "f" + n + ".png", type: "image/png", size: 3, ...over });
const file = (name = "cat.png") => new File([new Uint8Array(3)], name, { type: "image/png" });
const refused = (code: string) => Object.assign(new Error(code), { code });
const flush = () => new Promise((r) => setTimeout(r, 0));

function rig(media: Partial<MediaPorts> = {}, host: { media?: boolean } = {}) {
  let paused = false;
  let n = 0;
  const ports: MediaPorts = {
    upload: vi.fn(async () => ref(++n)),
    remove: vi.fn(async () => undefined),
    url: (thread, id) => "/m/" + encodeURIComponent(thread) + "/" + id,
    maxBytes: 10,
    ...media,
  };
  const store = meetingStore({ media: () => (host.media === false ? undefined : ports), paused: () => paused });
  return { store, media: ports, pause: (v: boolean) => (paused = v) };
}

const project = "meeting:project";

test("the thread of a meeting is named by its scope, as the server names it", () => {
  expect(meetingKey("project")).toBe("meeting:project");
  expect(meetingKey("task/a")).toBe("meeting:task/a");
});

test("a meeting offers files only with the host's ports, outside a pause and up to four", async () => {
  const r = rig();
  expect(r.store.canAttach(project)).toBe(true);
  expect(rig({}, { media: false }).store.canAttach(project)).toBe(false);
  r.pause(true);
  expect(r.store.canAttach(project)).toBe(false);
  r.pause(false);
  for (let i = 0; i < 4; i += 1) await r.store.attach(project, file());
  expect(r.store.canAttach(project)).toBe(false);
});

test("a file of a meeting is a draft of that meeting's thread and of no other", async () => {
  const r = rig();
  await r.store.attach(project, file());
  expect(r.media.upload).toHaveBeenCalledWith(project, expect.any(File), expect.any(AbortSignal));
  expect(r.store.thread(project).files.map((f) => f.file)).toEqual([ref(1)]);
  for (const other of [meetingKey("task/a"), "direct:mira", "group:ops"]) expect(r.store.thread(other).files).toEqual([]);
  await r.store.attach(meetingKey("task/a"), file());
  expect(r.media.upload).toHaveBeenLastCalledWith("meeting:task/a", expect.any(File), expect.any(AbortSignal));
  expect(r.store.ready(project)).toEqual([ref(1)]);
  expect(r.store.ready("meeting:task/a")).toEqual([ref(2)]);
});

test("a letter waits for a file that is uploading or was refused, and takes the ready ones in their order", async () => {
  const wait = deferred<MediaFile>();
  let n = 0;
  const r = rig({
    upload: vi.fn((_t: string, f: File) => (f.name === "slow.png" ? wait.promise : f.name === "bad.png" ? Promise.reject(refused("media_type_unsupported")) : Promise.resolve(ref(++n)))),
  });
  expect(r.store.busy(project)).toBe(false);
  await r.store.attach(project, file("a.png"));
  const slow = r.store.attach(project, file("slow.png"));
  expect(r.store.busy(project)).toBe(true);
  expect(r.store.ready(project)).toEqual([ref(1)]);
  wait.resolve(ref(9));
  await slow;
  await r.store.attach(project, file("bad.png"));
  expect(r.store.busy(project)).toBe(true);
  expect(r.store.ready(project)).toEqual([ref(1), ref(9)]);
  const failed = r.store.thread(project).files.find((f) => f.state === "failed");
  r.store.detach(project, failed?.key ?? "");
  expect(r.store.busy(project)).toBe(false);
});

test("once the line is sent its files leave the composer and stay on the server; until then they stay", async () => {
  const r = rig();
  await r.store.attach(project, file());
  await r.store.attach(project, file());
  await flush();
  expect(r.store.ready(project)).toHaveLength(2);
  const sent = r.store.ready(project);
  // Attached while the line was on its way: it did not go with it.
  await r.store.attach(project, file());
  r.store.settle(project, sent);
  expect(r.store.ready(project)).toEqual([ref(3)]);
  r.store.settle(project, [ref(3)]);
  expect(r.store.thread(project).files).toEqual([]);
  expect(r.store.ready(project)).toEqual([]);
  expect(r.media.remove).not.toHaveBeenCalled();
});

test("the line of a meeting is the text and then one marker per file; an empty line and a too long one are not sent", () => {
  expect(meetingLetter("look", [ref(1), ref(2)])).toBe("look\n" + marker(ref(1)) + "\n" + marker(ref(2)));
  expect(meetingLetter("  look \r\n", [])).toBe("look");
  expect(meetingLetter("", [ref(1)])).toBe(marker(ref(1)));
  expect(meetingLetter("with\u0007 control", [])).toBe("with control");
  expect(meetingLetter("", [])).toBeUndefined();
  expect(meetingLetter("   ", [])).toBeUndefined();
  expect(meetingLetter("password: hunter2", [])).toBe("password: hunter2");
  // The journal takes 1600 characters in all: the files count.
  const long = ref(3, { name: "n".repeat(200) });
  expect(meetingLetter("x".repeat(1600), [])).toHaveLength(1600);
  expect(meetingLetter("x".repeat(1600), [ref(1)])).toBeUndefined();
  expect(meetingLetter("x".repeat(1200), [long, long, long, long])).toBeUndefined();
});

function tray(r: ReturnType<typeof rig>) {
  return renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Tray id={project} store={r.store} />
    </LocaleProvider>,
  );
}

test("the meeting's tray shows a clip only when the host gave files; no microphone stands beside it", () => {
  const out = tray(rig());
  expect(out).toContain('aria-label="Attach a photo, video or file"');
  expect(out).not.toContain('aria-label="Record a voice message"');
  expect(tray(rig({}, { media: false }))).toBe("");
});

const person = (id: string): Person => ({ id, name: id, role: "Member", source: "Claude", fingerprint: id + "-1" });
const line = (id: string, who: Person, status: Line["status"], text: string): Line => ({
  id, at: 1, author: who, status, mode: "chat", text, replyTo: status === "captain" ? null : "q", truncated: false, automatic: false,
});

function transcript(lines: Line[], media?: MediaPorts) {
  const meeting: Meeting = { scope: "project", version: 1, members: [person("mira")], lines };
  const runtime: Runtime = { directory: { members: [], machines: [], subscriptions: [] }, language: "en", roster: [], ...(media ? { media } : {}) };
  return renderToStaticMarkup(
    <LocaleProvider initial="en">
      <Transcript runtime={runtime} snapshot={{ meeting, active: new Set(), loaded: true, unsaved: false }} locked={false} send={() => {}} address={() => {}} />
    </LocaleProvider>,
  );
}

test("the captain's line shows its files in place under the meeting's thread, and never the raw marker", () => {
  const { media } = rig();
  const body = ["Here", marker(ref(1)), marker(ref(2, { name: "voice.webm", type: "audio/webm" })), marker(ref(3, { name: "clip.mp4", type: "video/mp4" })), marker(ref(4, { name: "plan.pdf", type: "application/pdf" }))].join("\n");
  const out = transcript([line("q", person("captain"), "captain", body)], media);
  expect(out).not.toContain("[[hh-file");
  expect(out).toContain("Here");
  expect(out).toContain('<img src="/m/meeting%3Aproject/' + "1".repeat(32) + '" alt="f1.png"');
  expect(out).toMatch(/<audio[^>]*src="\/m\/meeting%3Aproject\/2{32}"/);
  expect(out).toMatch(/<video[^>]*src="\/m\/meeting%3Aproject\/3{32}#t=0\.001"/);
  expect(out).toContain('href="/m/meeting%3Aproject/' + "4".repeat(32) + '" download="plan.pdf"');
  // Without the host's ports the files are named, not shown, and still no marker.
  const bare = transcript([line("q", person("captain"), "captain", body)]);
  expect(bare).not.toContain("[[hh-file");
  expect(bare).not.toContain("<img");
  expect(bare).toContain("f1.png");
});

test("an agent's reply with a marker stays text: only the captain's own lines carry files", () => {
  const { media } = rig();
  const out = transcript([line("q", person("captain"), "captain", "Look"), line("r", person("mira"), "answered", "see\n" + marker(ref(1)))], media);
  expect(out).not.toContain("<img");
  expect(out).toContain("[[hh-file:" + "1".repeat(32));
});
