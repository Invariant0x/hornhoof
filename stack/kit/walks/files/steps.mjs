// Runs inside the ship: `node -`. One PASS or FAIL line a point.
import { createHash } from "node:crypto";
import { person, point, see, records, aboard, ask, call } from "/stand/talk.mjs";
const owner = person();
await owner("POST", "/api/shared/membership/setup", { name: "Stand", email: "stand@example.test", password: "stand-password" });
await aboard(owner, ["Lara", "Uma"]);
const board = (await records(owner))["shared/assignments"];
const boardSet = await owner("POST", "/api/project", { "shared/assignments": { revision: board?.revision ?? 0, value: { scope: "stand", subgoals: [], ...board?.value,
  items: [...(board?.value.items ?? []), { id: "t-files", title: "Splash music", detail: "Cover and music", status: "pending", ownerIds: ["lara", "uma"] }] } } });
point("a task for both is on the board", boardSet.status === 200, see(boardSet));

const media = "/api/shared/message-media/" + encodeURIComponent("meeting:task/t-files") + "/media";
// The core takes a file only by its path from the folder of the agent's work.
await ask(owner, "lara", "sh cp /tmp/cover.png /tmp/theme.mp3 .");
const handed = [await call(owner, "lara", "hand_in_file", { path: "cover.png" }), await call(owner, "lara", "hand_in_file", { path: "theme.mp3" })];
const put = await call(owner, "lara", "board_change", { change: [{ id: "t-files", files: ["cover.png", "theme.mp3"] }] });
point("both files are handed in and put on the task", !/refused|failed/.test(handed.join(" ") + put) && put !== "", handed.join(" | ") + " | " + put);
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
const listed = await call(owner, "uma", "list_files");
point("the next agent lists the task's files", ["cover.png", "theme.mp3", "brief.pdf"].every((n) => listed.includes(n)), listed);
const took = await call(owner, "uma", "take_file", { file: "brief.pdf" });
// The path the ship tells is from the folder of her work: she reads it there.
const at = /imports\/[0-9a-f]+\/brief\.pdf/.exec(took)?.[0];
const sum = at ? await ask(owner, "uma", `sh sha256sum ${at}`) : "";
point("the next agent takes the captain's PDF whole", sum.includes(createHash("sha256").update(pdf).digest("hex")), took + sum);

const invited = await owner("POST", "/api/shared/membership/invitations", { email: "olga@example.test" });
const member = person();
const joined = await member("POST", "/api/shared/membership/accept", { email: "olga@example.test", name: "Olga", password: "stand-password", token: invited.value?.token });
point("a member signed in", joined.status === 200, invited.status + " " + joined.status + " " + JSON.stringify(joined.value));
const theirs = await member("GET", media);
point("the member reads the task's list", theirs.status === 200 && theirs.value.files?.length === 3, theirs.status + " " + JSON.stringify(theirs.value));
const taken = file("cover.png") && (await member("GET", `${media}/${file("cover.png").id}`));
point("the member downloads a file of the task", taken?.status === 200, taken?.status);
const talk = await member("GET", "/api/shared/message-media/direct:lara/media");
point("the member is refused the talk's files", talk.status === 403, talk.status);
const attach = await member("POST", media, pdf, { "content-type": "application/pdf", "x-file-name": "x.pdf" });
point("the member cannot attach", attach.status === 403, attach.status);
