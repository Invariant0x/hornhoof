#!/bin/sh
# The client takes plain http for its gateway only on loopback: a forwarder there to the stub, one per ship.
/usr/local/bin/node -e 'const net=require("net");net.createServer(a=>{const b=net.connect(8765,"stub");a.pipe(b).pipe(a);a.on("error",()=>b.destroy());b.on("error",()=>a.destroy())}).on("error",()=>process.exit()).listen(8765,"127.0.0.1")' </dev/null >/dev/null 2>&1 &
sleep 1
export AGY_LLM_GATEWAY_URL=http://127.0.0.1:8765 AGY_LLM_GATEWAY_API_KEY=made-up
exec /opt/agy/antigravity "$@"
