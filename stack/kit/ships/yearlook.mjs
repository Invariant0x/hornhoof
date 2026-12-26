// What a year's ship looks like at one moment: disk by folder, the files of state, the server's memory, and each
// page with its time and its bytes.
import { container, docker, onServer, session } from "./stand.mjs";

const PAGES = [
  ["index", "/"], ["project", "/api/project"], ["summary", "/api/shared/inbox/summary"],
  ["officer", "/api/shared/inbox/a00/page?limit=20"], ["agent", "/api/shared/inbox/a05/recent"],
  ["lounge", "/api/shared/inbox/groups/crew/messages"], ["groups", "/api/shared/inbox/groups"],
  ["files", "/api/shared/message-media/files"], ["teamlog", "/api/shared/team-log"], ["routines", "/api/directions/ship/routines"],
];

async function page(route) {
  const call = await session(1);
  const times = [];
  let last = { status: 0, text: "" };
  for (let i = 0; i < 5; i++) {
    const start = performance.now();
    try { last = await call("GET", route); times.push(performance.now() - start); } catch { times.push(30_000); }
  }
  times.sort((a, b) => a - b);
  return { ms: Math.round(times[2]), worst: Math.round(times[4]), bytes: Buffer.byteLength(last.text), status: last.status };
}

const inShip = (script) => docker("exec", container(1), "sh", "-c", script).trim();

const RECORD = `
import json,sys
agent,token=sys.argv[1],sys.argv[2]
d=json.load(open('/data/inbox/'+agent+'.json'))
for row in d.get('entries') or []:
    if row['Letter'].get('text','').startswith(token+'.'):
        m=d['meta'].get(row['Letter']['id'],{})
        print(json.dumps({'state':m.get('deliveryState'),'row':row.get('state'),'completedAtMs':m.get('completedAtMs'),'firstClaimedAtMs':m.get('firstClaimedAtMs'),'claim':m.get('batchId'),'answer':(m.get('responseText') or '')[:60]}))
        break
else: print(json.dumps({'state':'not in the box'}))
`;

/** What the ship's mailbox of `agent` holds of the letter that begins with `token`. */
export function record(agent, token) {
  try { return JSON.parse(docker("exec", container(1), "python3", "-I", "-c", RECORD, agent, token)); }
  catch (error) { return { state: "not read", why: String(error.message).slice(0, 200) }; }
}

/** The ids of the tasks that have left the board for the ship's files. */
export function gone() {
  const script = "import glob,json; print(json.dumps([t['id'] for f in glob.glob('/data/state/tasks-done/*.json') for t in json.load(open(f))]))";
  try { return JSON.parse(docker("exec", container(1), "python3", "-I", "-c", script)); } catch { return []; }
}

export async function look() {
  const pages = {};
  for (const [name, route] of PAGES) pages[name] = await page(route);
  const sizes = (script) => Object.fromEntries(inShip(script).split("\n").filter(Boolean).map((l) => l.split(/\s+/)).map(([bytes, at]) => [at, +bytes]));
  const server = onServer(1, "awk '/VmRSS/{print $2}' $p/status");
  return {
    disk: sizes("du -sb /data /var/lib/hornhoof-private; du -sb /data/* /var/lib/hornhoof-private/* 2>/dev/null"),
    state: sizes("find /data -type f -printf '%s %P\\n' | sort -rn | head -25"),
    files: +inShip("find /data /var/lib/hornhoof-private -type f | wc -l"),
    serverMB: Math.round(+server.split("\n")[0] / 1024),
    memoryMB: Math.round(+inShip("cat /sys/fs/cgroup/memory.current") / 2 ** 20),
    processes: +inShip("ls -d /proc/[0-9]* | wc -l"),
    pages,
  };
}
