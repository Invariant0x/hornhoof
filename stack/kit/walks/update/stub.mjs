// The other side of the update walk, in the model stub's container: the releases (/www on 8000), and a letter that
// says SLOW gets a turn of a minute.
import { createReadStream, existsSync } from "node:fs";
import http from "node:http";
import path from "node:path";

http.createServer((request, response) => {
  const file = path.join("/www", path.basename(request.url));
  if (!existsSync(file)) return response.writeHead(404).end();
  createReadStream(file).pipe(response);
}).listen(8000, "0.0.0.0");

export default (said) => (/SLOW/.test(said.split("\n").slice(-3).join("\n")) ? "sleep 60" : undefined);
