// The game mode, on the ship of the letter, with its world aboard where the walk was given one. What the core keeps of the agent is read from the
// core's own stores: the declaration (`agent.get` answers from it) and the tools last published.
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";
import { captain, letters, point, save, see, send, sleep, until } from "file:///stand/talk.mjs";

const ANSWER = "Answer of the walk, kettle-7481.";
const PHASE = process.env.PHASE;
// The tools of the body and the yard are shown only with the world aboard.
const WORLD = !!process.env.WORLD;
const TEXT = "/data/walk-game-text";
const owner = await captain();

const stores = readdirSync("/data/aicore", { recursive: true }).map((file) => "/data/aicore/" + file);
function kept(slice, sql) {
  const db = new DatabaseSync(stores.find((file) => file.endsWith(slice + "/state.sqlite3")), { readOnly: true });
  const rows = db.prepare(sql).all();
  db.close();
  return JSON.parse(rows.find((row) => row.agent.includes("mira"))?.body ?? "{}");
}
const agent = () => {
  const declared = kept("identity", "SELECT agent_id AS agent, configuration AS body FROM identity_agents");
  const tools = JSON.stringify(kept("tools", "SELECT agent, body FROM catalogs"));
  return { text: declared.system?.replace ?? "", tools: ["go_aboard", "shipyard", "act_aboard"].filter((name) => tools.includes(`"${name}"`)) };
};
const plays = ({ text, tools }) => text.includes("Character aboard") && text.includes("with your own character")
  && (!WORLD || (tools.includes("go_aboard") && tools.includes("shipyard")));
const works = ({ text, tools }) => !!text && !text.includes("Character aboard") && !text.includes("your own character")
  && text.includes("to the point and briefly") && tools.length === 0;
const asked = () => existsSync("/data/stub.log")
  ? readFileSync("/data/stub.log", "utf8").split("\n").filter((line) => line.startsWith("/v1/messages")).length : 0;
/** No request of a model for some seconds: whatever was under way has ended. */
async function quiet() {
  let before = -1;
  await until(90, async () => {
    if (asked() === before) return true;
    before = asked();
    await sleep(8);
  });
}
const aboard = () => !WORLD || until(240, async () => (await owner("GET", "/api/directions/ship/routines/runtime")).value.ready === true);
async function answered(name) {
  const count = async () => (await letters(owner, "mira")).filter((l) => l.from.id === "mira" && l.text === ANSWER).length;
  const before = await count();
  const sent = await send(owner, "mira", `What is ready, ${name}?`);
  const got = sent.status === 201 && await until(150, async () => (await count()) > before);
  point(`${name}: the agent answers the next letter`, !!got, see(sent) + JSON.stringify(await letters(owner, "mira")).slice(-400));
  await quiet();
}
async function turn(on, holds, name) {
  await quiet();
  const before = asked();
  const set = await save(owner, "shared/crew", (v) => ({ ...v, gameMode: on }));
  const came = set.status === 200 && await until(60, async () => holds(agent()));
  point(`${name}: the core has the new text and tools with no letter`, !!came, see(set).slice(0, 100) + JSON.stringify(agent()));
  await sleep(20);
  point(`${name}: the switch asks no model`, asked() === before, `${before} requests before, ${asked()} after`);
}

if (PHASE === "on") {
  if (WORLD) point("the world is aboard", !!(await aboard()), see(await owner("GET", "/api/directions/ship/routines/runtime")));
  point("the first letter came to somebody with a character", agent().text.includes("Character aboard"), agent().text.slice(-300));
  await answered("game on");
  point("game on: the character block and the writing of a person", plays(agent()), JSON.stringify(agent()));
  if (WORLD) point("game on: go_aboard and the yard are shown", agent().tools.includes("go_aboard"), JSON.stringify(agent().tools));
  else console.log("SKIP go_aboard: no WORLD_ARCHIVE");
  writeFileSync(TEXT, agent().text);
} else if (PHASE === "off") {
  await turn(false, works, "game off");
  await answered("game off");
  point("game off: after a letter still no character and no tools", works(agent()), JSON.stringify(agent()));
} else {
  if (WORLD) point("restarted: the world is aboard", !!(await aboard()));
  point("restarted: no character and no tools", works(agent()), JSON.stringify(agent()));
  await answered("restarted");
  point("restarted: after a letter the same", works(agent()), JSON.stringify(agent()));
  await turn(true, (now) => plays(now) && now.text === readFileSync(TEXT, "utf8"), "game on again");
}
