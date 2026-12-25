// Runs inside the trial ship (node - <command> <json>). Plants what an agent team leaves behind, hashes the work.
const fs = require("fs"), path = require("path"), crypto = require("crypto"), cp = require("child_process");
const D = "/data/fill", P = "/var/lib/hornhoof-private", A = P + "/agent-runtime/fill", H = P + "/provider/fill";
const MB = 1 << 20, TAG = "Signature: 8a477f597d28d172789f06886806bc55\n";
const block = crypto.randomBytes(MB);
let serial = Date.now();
function put(file, data) { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, data); }
// `bytes` of different files of `each` bytes below `dir`.
function bulk(dir, bytes, each = 64 << 10) {
  for (let i = 0; i * each < bytes; i++) {
    const b = Buffer.from(block.subarray(0, Math.min(each, bytes - i * each)));
    b.writeUIntBE(++serial, 0, 6);
    put(`${dir}/${i % 50}/f${serial}`, b);
  }
}
const age = (p, hours) => { const t = new Date(Date.now() - hours * 3600e3); fs.utimesSync(p, t, t); };
function project(dir, bytes) {
  put(dir + "/package.json", '{"name":"p","version":"1.0.0"}');
  put(dir + "/package-lock.json", '{"name":"p","lockfileVersion":3,"packages":{}}');
  put(dir + "/src/work.js", `// work ${++serial}\n`);
  bulk(dir + "/node_modules/pkg", bytes);
  return dir + "/node_modules";
}
function repo(dir) {
  fs.mkdirSync(dir, { recursive: true });
  const git = (...a) => cp.execFileSync("git", ["-C", dir, "-c", "user.name=t", "-c", "user.email=t@example.com", ...a]);
  git("init", "-q"); put(dir + "/committed.txt", `committed ${++serial}\n`); git("add", "-A"); git("commit", "-qm", "work");
  put(dir + "/uncommitted.txt", `uncommitted ${++serial}\n`);
}
const commands = {
  // { quota, tag, share }: fetchable things worth share*quota, each with its own age; the oldest must go first.
  wave({ quota, tag, share = 0.8 }) {
    const all = quota * share, made = [];
    const add = (at, hours) => { age(at, hours); made.push({ at, hours }); };
    for (let i = 0; i < 6; i++) { const c = `${D}/${tag}/copy${i}`; repo(c); add(project(c + "/web", all * 0.075), 60 - i * 5); }
    for (let i = 0; i < 4; i++) { const c = `${A}/${tag}/rust${i}`; put(c + "/src/main.rs", `// ${++serial}`); bulk(c + "/target/debug", all * 0.0625, MB); put(c + "/target/CACHEDIR.TAG", TAG); add(c + "/target", 58 - i * 7); }
    for (const [at, part, hours] of [[`${H}/${tag}/.npm/_cacache`, 0.15, 47], [`${H}/${tag}/.cargo/registry`, 0.07, 33], [`${H}/${tag}/.cargo/git`, 0.03, 22], [`${A}/${tag}/line/.cache`, 0.05, 11]]) { bulk(at, all * part); add(at, hours); }
    return made;
  },
  // Things that look alike and are work: no lock file, a target without the tag, plain files.
  work({ tag, bytes }) {
    const dir = `${D}/${tag}/work`;
    put(dir + "/nolock/package.json", "{}"); bulk(dir + "/nolock/node_modules/a", bytes * 0.1);
    bulk(dir + "/untagged/target", bytes * 0.1, MB); bulk(dir + "/files", bytes * 0.8, MB); bulk(`${A}/${tag}/notes`, 4 * MB);
    return [dir, `${A}/${tag}/notes`];
  },
  clients() {
    const made = [];
    for (const v of ["1.0.0", "2.0.0"]) bulk(`${P}/clients/kimi/${v}`, 40 * MB, MB);
    put(`${P}/clients/kimi.json`, JSON.stringify({ current: { version: "2.0.0", sha256: Array(32).fill(0), bytes: 1 } }));
    made.push({ at: `${P}/clients/kimi/1.0.0`, hours: 0, former: true });
    return made;
  },
  // A project installed by npm itself, from a tarball, with no network.
  npm({ bytes }) {
    const dir = `${D}/npm/copy`, src = `${D}/npm/package`;
    repo(dir); put(src + "/package.json", '{"name":"big","version":"1.0.0"}'); bulk(src + "/data", bytes, MB);
    cp.execSync(`tar -czf ${D}/npm/big.tgz -C ${D}/npm package && rm -rf ${src}`);
    put(dir + "/web/package.json", '{"name":"w","version":"1.0.0","dependencies":{"big":"file:../../big.tgz"}}');
    commands.run(dir + "/web", "install");
    age(dir + "/web/node_modules", 90);
    return [{ at: dir + "/web/node_modules", hours: 90 }];
  },
  run(cwd, what) { cp.execSync(`npm ${what} --offline --no-audit --no-fund`, { cwd, env: { ...process.env, HOME: `${D}/npm/home` }, stdio: "pipe" }); },
  ci() { const t = Date.now(); commands.run(`${D}/npm/copy/web`, "ci"); return { ms: Date.now() - t }; },
  tmp() {
    const dir = "/tmp/fill"; const at = project(dir + "/proj", 150 * MB); put(dir + "/notes", "kept " + ++serial);
    return [{ at, hours: 0, tmp: true }];
  },
  brim() { let n = 0; for (const size of [MB, 4096]) { try { for (;;) fs.writeFileSync(`/tmp/junk-${size}-${n++}`, block.subarray(0, size)); } catch {} } const s = fs.statfsSync("/tmp"); return { free: s.bavail * s.bsize }; },
  unbrim() { for (const f of fs.readdirSync("/tmp")) if (f.startsWith("junk-")) fs.rmSync("/tmp/" + f); return {}; },
  // sha256 of every file of work: everything planted outside the folders that may go.
  hash({ candidates }) {
    const gone = new Set(candidates), out = {};
    const walk = (d) => { let list = []; try { list = fs.readdirSync(d, { withFileTypes: true }); } catch {} for (const e of list) { const p = d + "/" + e.name; if (gone.has(p) || p === D + "/npm/home") continue; if (e.isDirectory()) walk(p); else if (e.isFile()) out[p] = crypto.createHash("sha256").update(fs.readFileSync(p)).digest("hex"); } };
    for (const root of [D, A, H, "/tmp/fill"]) walk(root);
    return out;
  },
  // One line when a folder that may go goes or comes back.
  watch({ candidates }) {
    const there = new Map(candidates.map((c) => [c, fs.existsSync(c)]));
    setInterval(() => { for (const [c, was] of there) { const is = fs.existsSync(c); if (is !== was) { there.set(c, is); console.log(JSON.stringify({ t: Date.now(), at: c, there: is })); } } }, 200);
    return new Promise(() => {});
  },
};
const [name, args] = process.argv.slice(2);
Promise.resolve(commands[name](JSON.parse(args || "{}"))).then((r) => console.log(JSON.stringify(r)));
