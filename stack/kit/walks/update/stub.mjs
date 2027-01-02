// The other side of the update walk, in a container of its own: the releases (/www on 8000).
import { createReadStream, existsSync } from "node:fs";
import http from "node:http";
import path from "node:path";

http.createServer((request, response) => {
  const file = path.join("/www", path.basename(request.url));
  if (!existsSync(file)) return response.writeHead(404).end();
  createReadStream(file).pipe(response);
}).listen(8000, "0.0.0.0");
