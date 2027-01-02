// usage (inside the ship): node - METHOD PATH [json]
const base = "http://127.0.0.1:8080";
const h = { origin: base, "x-hornhoof": "bridge", "content-type": "application/json" };
const login = await fetch(base + "/api/shared/membership/local", { method: "POST", headers: h, body: "{}" });
h.cookie = (login.headers.getSetCookie?.() ?? []).map((c) => c.split(";")[0]).join("; ");
const [method, path, body] = process.argv.slice(2);
const res = await fetch(base + path, { method, headers: h, body: body || undefined });
console.log(res.status, await res.text());
