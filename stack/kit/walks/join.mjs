// Prints the join line of a new computer: the ship's door of machines is on, so the line names it and pins its key.
const base = "http://127.0.0.1:8080";
const h = { origin: base, "x-hornhoof": "bridge", "content-type": "application/json" };
const login = await fetch(base + "/api/shared/membership/local", { method: "POST", headers: h, body: "{}" });
h.cookie = (login.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
const made = await fetch(base + "/api/shared/machines/fleet/code", { method: "POST", headers: h, body: "{}" });
const text = await made.text();
if (made.status !== 200) { console.error(made.status, text); process.exit(1); }
const { origin, server, code, fingerprint } = JSON.parse(text);
console.log(JSON.stringify({ origin, server, code, fingerprint }));
