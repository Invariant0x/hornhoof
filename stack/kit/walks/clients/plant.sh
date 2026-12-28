# The only file of this walk that knows how a ship lays a sign-in out. `plant_<client> $CLIENTSSHIP` makes a sign-in at the
# model stub with made-up keys and prints its profile id. A ship that runs another program changes this file alone.
PRIVATE=/var/lib/hornhoof-private/provider
added() { api "$1" POST /api/shared/providers/profiles "$2" | grep -o '"active":"[^"]*"' | cut -d'"' -f4; }
# The core's program is the image's own (`/app/dist/aicore`, the stand-in until the core's comes); its folder is
# /data/aicore.
# A real client of the program keeps its talks apart and reads no settings of the sign-in's home: the model stub is
# told to it as the machine's managed settings.
PROGRAM=(-v "$WALKS/clients/managed.json:/etc/claude-code/managed-settings.json:ro")
# The ship hands turns to the program: it has made its folder.
has_program() { docker exec "$1" test -S /data/aicore/socket; }
# Ends the program alone, not the consoles it started.
kill_program() {
  docker exec "$1" sh -c 'for p in /proc/[0-9]*; do tr "\0" " " < $p/cmdline 2>/dev/null | grep -q "/app/dist/aicore $" && kill -9 ${p#/proc/}; done; true'
}
# Without an account: the sign-in is written down as confirmed, as `walks/full` does, then the ship starts anew.
# confirm SHIP KIND ID
confirm() {
  api "$1" POST /api/shared/providers/profiles "{\"action\":\"add\",\"kind\":\"$2\",\"name\":\"Walk\"}" >/dev/null
  docker exec "$1" node -e 'const fs=require("fs"),f="/data/provider/profiles.json",b=fs.existsSync(f)?JSON.parse(fs.readFileSync(f)):{active:"",profiles:[]},[kind,id]=process.argv.slice(1);
if(!b.profiles.some(p=>p.id===id)) b.profiles.push({id,name:"Walk",kind,calls:0,limit:0,week:0,confirmed:true}); fs.mkdirSync("/data/provider",{recursive:true}); fs.writeFileSync(f,JSON.stringify(b))' "$2" "$3"
  docker restart "$1" >/dev/null
  up "$1"
}
put() { printf '%s\n' "$3" | docker exec -i "$1" sh -c 'umask 077; mkdir -p "$(dirname "$1")" && cat > $CLIENTS"$1"' sh "$2"; }
plant_claude() {
  local id=p18f3e24000000001
  put "$1" "$PRIVATE/claude/$id/claude-oauth-token" sk-ant-oat01-made-up
  put "$1" "$PRIVATE/claude/$id/settings.json" '{"env":{"ANTHROPIC_BASE_URL":"http://stub:8765"}}'
  confirm "$1" claude "$id"
  echo "$id"
}
plant_kimi() {
  local id=p18f3e24000000003
  put "$1" "$PRIVATE/kimi/$id/credentials/made-up.json" '{}'
  put "$1" "$PRIVATE/kimi/$id/config.toml" 'default_model = "stub"
[providers.stub]
type = "openai"
base_url = "http://stub:8765/v1"
api_key = "made-up"
[models.stub]
provider = "stub"
model = "stub-1"
max_context_size = 100000'
  confirm "$1" kimi "$id"
  echo "$id"
}
plant_opencode() { added "$1" '{"action":"add","kind":"local_model","name":"Walk","protocol":"openai","baseUrl":"http://stub:8765/v1","model":"stub-1","key":"made-up"}'; }
plant_codex() {
  local id=p18f3e24000000004
  put "$1" "/data/provider/profiles/$id/config.toml" 'model_provider = "stub"
model = "stub-1"
[model_providers.stub]
name = "stub"
base_url = "http://stub:8765/v1"
wire_api = "responses"
requires_openai_auth = false'
  confirm "$1" plan "$id"
  echo "$id"
}
plant_antigravity() {
  local id=p18f3e24000000005
  put "$1" "$PRIVATE/antigravity/$id/.gemini/antigravity-cli/cache/onboarding.json" '{"enterpriseOnboardingComplete":true,"consumerOnboardingComplete":true,"onboardingComplete":true}'
  confirm "$1" antigravity "$id"
  echo "$id"
}
# The ship fetches the client when a sign-in is first asked for; no sign-in is made.
fetch_claude() {
  local id
  id=$(added "$1" '{"action":"add","kind":"claude","name":"Fetch"}')
  api "$1" POST /api/shared/providers/login "{\"expectedProfile\":\"$id\",\"attempt\":\"attempt-000000000001\"}"
  for _ in $(seq 300); do
    docker exec "$1" sh -c 'find $CLIENTS/data /var/lib/hornhoof-private -type f -name claude -size +100M 2>/dev/null | grep -q .' && break
    sleep 1
  done
  api "$1" POST /api/shared/providers/cancel "{\"expectedProfile\":\"$id\",\"attempt\":\"attempt-000000000001\"}" >/dev/null
  api "$1" POST /api/shared/providers/profiles "{\"action\":\"delete\",\"id\":\"$id\"}" >/dev/null
}
CLIENTS=/var/lib/hornhoof-private/clients/claude
has_client() { docker exec "$1" sh -c "find $CLIENTS -type f -name claude -size +100M | grep -q ."; }
old_client() { docker exec "$1" sh -c "mkdir -p $CLIENTS/2.0.0 && head -c 1000000 /dev/zero > $CLIENTS/2.0.0/claude && chmod 755 $CLIENTS/2.0.0/claude"; }
has_old_client() { docker exec "$1" test -e $CLIENTS/2.0.0; }
# The task repository of the ship: the key in the vault and the record that names it.
plant_repo() {
  local entry
  entry=$(api "$1" POST /api/shared/vault '{"name":"Stand key","site":"stand.test","login":"stand","secret":"made-up"}' >/dev/null; api "$1" GET /api/shared/vault | grep -o '"id":"[^"]*"' | head -1 | cut -d'"' -f4)
  put "$1" /data/repository/record.json "{\"url\":\"https://gitstand:8443/shop.git\",\"branch\":\"main\",\"entry\":\"$entry\"}"
}
