// Runs inside the ship: `node - STUB_URL`. One PASS or FAIL line a point.
import { createHash } from "node:crypto";
const base = "http://127.0.0.1:8080";
const stub = process.argv[2];
const point = (name, ok, seen = "") => console.log((ok ? "PASS " : "FAIL ") + name + (ok ? "" : " :: " + String(seen).slice(0, 400)));
function person() {
  const h = { origin: base, "x-hornhoof": "bridge" };
  return async (method, path, body, headers = {}) => {
    const json = body && !Buffer.isBuffer(body);
    const r = await fetch(base + path, { method, headers: { ...h, ...(json ? { "content-type": "application/json" } : {}), ...headers }, body: json ? JSON.stringify(body) : body });
    const cookie = (r.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
    if (cookie) h.cookie = cookie;
    const bytes = Buffer.from(await r.arrayBuffer());
    let value; try { value = JSON.parse(bytes.toString()); } catch { value = bytes.toString().slice(0, 300); }
    return { status: r.status, type: r.headers.get("content-type"), value, bytes };
  };
}
const owner = person();
const setup = await owner("POST", "/api/shared/membership/setup", { name: "Stand", email: "stand@example.test" });
const added = await owner("POST", "/api/shared/providers/profiles", { action: "add", kind: "local_model", name: "Stub", protocol: "openai", baseUrl: stub, model: "stub-1", key: "" });
const profile = added.value?.active;
const records = (await owner("GET", "/api/project")).value.records ?? {};
const crew = records["shared/crew"], board = records["shared/assignments"];
const captain = crew?.value.members?.find((m) => m.kind === "human") ?? { id: "captain", name: "Stand", role: "Owner", kind: "human" };
const agent = (id, name) => ({ id, name, kind: "agent", role: "Developer", machineId: "local", subscriptionId: "s-stub" });
const crewSet = await owner("POST", "/api/project", { "shared/crew": { revision: crew?.revision ?? 0, value: { ...crew?.value, locale: "en",
  machines: [{ id: "local", name: "Stand", platform: "Linux", online: true }],
  subscriptions: [{ id: "s-stub", name: "Stub", provider: "Local model", ownerId: captain.id, machineId: "local", profileId: profile, enabled: true }],
  members: [captain, agent("lara", "Lara"), agent("uma", "Uma")] } } });
const boardSet = await owner("POST", "/api/project", { "shared/assignments": { revision: board?.revision ?? 0, value: { scope: "stand", subgoals: [], ...board?.value,
  items: [...(board?.value.items ?? []), { id: "t-files", title: "Splash music", detail: "Cover and music", status: "pending", ownerIds: ["lara", "uma"] }] } } });
point("the stand is set up", [setup, added, crewSet, boardSet].every((r) => r.status === 200), [setup, added, crewSet, boardSet].map((r) => r.status + " " + JSON.stringify(r.value).slice(0, 120)));

const turn = (agentId, message) => owner("POST", "/api/shared/providers/chat", { expectedProfile: profile, agentId, taskId: "t-files", message });
const media = "/api/shared/message-media/" + encodeURIComponent("meeting:task/t-files") + "/media";
const first = await turn("lara", "HAND-IN-FILES");
point("the first agent's turn answered and both puts went through", first.status === 200 && /PUT exit 0/.test(JSON.stringify(first.value)), first.status + " " + JSON.stringify(first.value));
let list = await owner("GET", media);
const file = (name) => list.value?.files?.find((f) => f.name === name);
point("the card's list has the picture and the mp3 as made", ["cover.png", "theme.mp3"].every((n) => file(n)?.from === "made"), list.status + " " + JSON.stringify(list.value));
for (const [name, type] of [["cover.png", "image/png"], ["theme.mp3", "audio/mpeg"]]) {
  const got = file(name) && (await owner("GET", `${media}/${file(name).id}`));
  point(`${name} comes with the type that plays in place (${type})`, got?.status === 200 && got.type === type && got.bytes.length === file(name).size, got && got.status + " " + got.type);
}
const sound = file("theme.mp3") && (await owner("GET", `${media}/${file("theme.mp3").id}`, undefined, { range: "bytes=0-99" }));
point("the player may seek in the mp3 (206)", sound?.status === 206 && sound.bytes.length === 100, sound?.status);

const pdf = Buffer.from("%PDF-1.4\n% stand brief\n1 0 obj<<>>endobj\ntrailer<<>>\n%%EOF\n");
const sent = await owner("POST", media, pdf, { "content-type": "application/pdf", "x-file-name": "brief.pdf" });
const kept = sent.status === 201 && (await owner("POST", `${media}/${sent.value.id}/keep`));
list = await owner("GET", media);
point("the captain's PDF is attached and kept as used", kept?.status === 204 && file("brief.pdf")?.from === "used", sent.status + " " + JSON.stringify(sent.value) + " " + kept?.status);
const next = await turn("uma", "TAKE-FILES");
const said = JSON.stringify(next.value);
point("the next agent lists the task's files", ["cover.png", "theme.mp3", "brief.pdf"].every((n) => said.includes(n)), next.status + " " + said);
point("the next agent takes the captain's PDF whole", said.includes(createHash("sha256").update(pdf).digest("hex")), said);

const invited = await owner("POST", "/api/shared/membership/invitations", { email: "olga@example.test" });
const member = person();
const joined = await member("POST", "/api/shared/membership/accept", { email: "olga@example.test", name: "Olga", token: invited.value?.token });
point("a member signed in", joined.status === 200, invited.status + " " + joined.status + " " + JSON.stringify(joined.value));
const theirs = await member("GET", media);
point("the member reads the task's list", theirs.status === 200 && theirs.value.files?.length === 3, theirs.status + " " + JSON.stringify(theirs.value));
const taken = file("cover.png") && (await member("GET", `${media}/${file("cover.png").id}`));
point("the member downloads a file of the task", taken?.status === 200, taken?.status);
const talk = await member("GET", "/api/shared/message-media/direct:lara/media");
point("the member is refused the talk's files", talk.status === 403, talk.status);
const put = await member("POST", media, pdf, { "content-type": "application/pdf", "x-file-name": "x.pdf" });
point("the member cannot attach", put.status === 403, put.status);
