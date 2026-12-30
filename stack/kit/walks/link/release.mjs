// Inside the walk's ship: gives the name it took back to hornhoof.org. The key is never printed.
import { createDecipheriv } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";

const file = readdirSync("/data", { recursive: true }).find((path) => path.endsWith("public-link.sealed.json"));
if (!file) process.exit(0); // no name was taken
const { nonce, ciphertext } = JSON.parse(readFileSync(`/data/${file}`, "utf8"));
const sealed = Buffer.from(ciphertext, "base64");
const open = createDecipheriv("aes-256-gcm", Buffer.from(process.env.HORNHOOF_LINK_WRAP_KEY, "base64"), Buffer.from(nonce));
open.setAAD(Buffer.from("hornhoof/public-link/v1"));
open.setAuthTag(sealed.subarray(-16));
const { name, key } = JSON.parse(Buffer.concat([open.update(sealed.subarray(0, -16)), open.final()]));
const answer = await fetch(`https://hornhoof.org/api/v1/bindings/${name}`, { method: "DELETE", headers: { authorization: `Bearer ${key}` } });
console.log("gave the name back:", answer.status);
if (!answer.ok) process.exit(1);
