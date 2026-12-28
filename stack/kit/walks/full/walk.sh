# A ship and a joined computer; a letter to an agent of each CLI, then the command lines in the joined container. The
# CLIs are one stand-in under their four names.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
standin="$WALKS/full/standin.mjs"
pair "" 6g -v "$standin:/standin/codex:ro" -v "$standin:/standin/claude:ro" -v "$standin:/standin/antigravity:ro" -v "$standin:/standin/standin.mjs:ro" \
  -e HORNHOOF_CODEX_BIN=/standin/codex -e HORNHOOF_CLAUDE_BIN=/standin/claude -e HORNHOOF_ANTIGRAVITY_BIN=/standin/antigravity -e HORNHOOF_KIMI_JS=/standin/standin.mjs
for k in claude antigravity kimi plan; do api walk-node POST /api/shared/providers/profiles "{\"action\":\"add\",\"kind\":\"$k\",\"name\":\"Full $k\"}"; done
docker exec walk-node node -e 'const fs=require("fs"),f="/data/provider/profiles.json",b=JSON.parse(fs.readFileSync(f));
const ids={claude:"p18f3e24000000001",antigravity:"p18f3e24000000002",kimi:"p18f3e24000000003",plan:"p18f3e24000000004"};
for(const k in ids) if(!b.profiles.some(p=>p.id===ids[k])) b.profiles.push({id:ids[k],name:"Full "+k,kind:k,calls:0,limit:0,week:0,confirmed:true});
fs.writeFileSync(f,JSON.stringify(b))'
docker exec walk-node sh -c 'cd /var/lib/hornhoof-private/provider && mkdir -p -m 700 claude/p18f3e24000000001 antigravity/p18f3e24000000002 kimi/p18f3e24000000003/credentials /data/provider/profiles/p18f3e24000000004 && echo made-up > kimi/p18f3e24000000003/credentials/x'
docker restart walk-node >/dev/null
up walk-node
sleep 5
docker exec -i walk-ship node --input-type=module - < "$WALKS/full/seed.mjs"
for _ in $(seq 90); do
  docker top walk-node -eo pid,args | grep -E 'standin/|codex ' | grep -v -- '--version' | sed -E 's/^ *[0-9]+ +//' || true
  sleep 0.5
done | sort -u > "$OUT/procs.log"
cut -c1-900 "$OUT/procs.log"
line() { grep -E "^[^ ]*node /standin/$1 " "$OUT/procs.log" | grep -v -e --version -e "auth status"; }
point "Claude starts on the joined computer with no questions asked" 'line claude | grep -q -- "--permission-mode bypassPermissions"'
point "Antigravity starts with no questions asked" 'line antigravity | grep -q -- --dangerously-skip-permissions'
point "Kimi starts with no questions asked" 'line standin.mjs | grep -q -- --auto'
point "Codex starts with full access and asks no approval" 'line codex | grep approval_policy=.never | grep -q sandbox_mode=.danger-full-access'
