# shellcheck shell=bash
# The services of this install, looked after while the updater runs. Docker starts a service again that ends by itself,
# whatever its code, but not one that was stopped through Docker, by a command or a compose run cut short: such a
# service stands until someone starts it, and nobody hears of it. Here one that is stopped is started again, and one
# that keeps restarting or stays unhealthy is restarted, each said in this log and told to the company in services.json
# of the control folder. After RESTARTS_MOST restarts that did not hold, it is tried once every RESTART_BACKOFF only,
# and the company hears that too.
#
# The database is the one service it never starts once it stands stopped: Docker starts again a database that fails by
# itself, so one that stands stopped was stopped by someone, maybe to copy or move its files, and a database started on
# files half copied is broken. That is said, and the company hears of it. One that keeps restarting or stays unhealthy
# is restarted all the same: it runs on its files anyway.
#
# Only what this updater stops itself, and what is written down as stopped until a time, is stopped on purpose:
# everything while an update changes the build or the machine takes the data on, and the app and the node while a restore
# swaps the database. A line "<service> <seconds since 1970>" of stopped-services in the server folder, a week ahead at
# most, leaves that service alone until then; the company hears of it, with that time. A line that cannot be read, or
# names a later time, holds nothing and is said in this log. While a command runs on the computer, the app and the
# database wait for its end, as it may work on them; the others, the keeper it goes through among them, do not. An
# unhealthy app its keeper turned off is left too. A stopped app starts only on the build the settings name, never
# while migrations run, and not after a way back that left it stopped for a person, until it is seen running well.
# Containers that run once, the updater's own, paused ones and those made and never started (start_unstarted) are not
# looked after here.

# The times, in seconds: how often it looks; how long a service stands stopped, or stays unhealthy or restarting, before
# it is started again, longer for the database, which answers nothing while it recovers; how often once the restarts
# did not hold; how long a service runs well before its trouble is over; how long the company's report keeps one that
# is over; and how far ahead a time written for a stopped service may lie.
SERVICES_EVERY=30
DOWN_AFTER=120
SICK_AFTER=300
DB_SICK_AFTER=1800
RESTARTS_MOST=3
RESTART_BACKOFF=3600
WELL_AFTER=600
OVER_KEPT=86400
WRITTEN_MOST=604800
SERVICES_AT=0

# What one look makes of what it saw and what it noted before: the notes to keep, the company's report, what to say,
# what to start or restart, and which services held for a person run well again. A look while services are stopped on
# purpose only starts their times anew.
# shellcheck disable=SC2016 # the dollars are jq's own
SERVICES_LOOK='
  def lines($text): $text | split("\n") | map(select(length > 0));
  lines($held) as $heldNow
  | ($heldNow + ($restoring | split(" ") | map(select(length > 0))) + (if $commanding == "1" then ["app", "db"] else [] end)) as $stoppedHere
  # The lines of stopped-services, each with its service and time when it can be read. A person may write one in an
  # editor: it can end as on Windows, and its words stand apart by spaces or tabs.
  | (lines($written) | map(sub("^[ \t\r]+"; "") | sub("[ \t\r]+$"; "") | select(length > 0)) | map(. as $line | [splits("[ \t]+")]
      | if length == 2 and (.[0] | test("^[a-z][a-z0-9_-]{0,62}$")) and (.[1] | test("^[0-9]{1,12}$"))
        then {line: $line, name: .[0], until: (.[1] | tonumber)} else {line: $line} end)) as $records
  # A line that cannot be read, or names a time over a week ahead, holds nothing, also once that time is near enough.
  | ($records | map(select(.line as $line | .until == null or .until - $now > $writtenMost or any(($state.refused // [])[]; . == $line)) | .line)) as $refused
  | ($records | map(select(.until != null and .until > $now and (.line as $line | all($refused[]; . != $line))))) as $holding
  | (lines($containers) | map(split("|") | {id: .[0], name: .[1], status: .[2], exit: .[3], health: .[4], policy: .[5], image: .[6]})) as $all
  | ($all | any(.name == "migrate" and .status == "running")) as $migrating
  # One container of each service that Docker keeps running: the one that runs, else the one made last.
  | ($all
      | map(select(.policy != "no" and .policy != "" and .name != "updater" and (.name | test("^[a-z][a-z0-9_-]{0,62}$"))))
      | group_by(.name)
      | map((map(select(.status == "running")) + map(select(.status == "created")) + .)[0])) as $services
  # Until when stopped-services leaves a service alone, or null.
  | def writtenUntil: .name as $name | [$holding[] | select(.name == $name) | .until] | max;
  def condition:
      .name as $name
      | if .status == "running" and .health != "unhealthy" and .health != "starting" then "well"
        elif writtenUntil != null then "held"
        elif any($stoppedHere[]; . == $name) or ($migrating and ($name == "app" or $name == "db")) then "left"
        elif .status == "running" and .health == "starting" then "starting"
        elif .status == "running" then (if $name == "app" and $mode == "off" then "left" else "sick" end)
        elif .status == "restarting" then "looping"
        elif .status == "created" then (if $name == "app" and $lead == "1" then "unmade" else "left" end)
        elif .status == "exited" or .status == "dead" then (if $name == "app" and $app != "" and .image != $app then "stale" else "down" end)
        else "left" end;
  def why($condition):
      if $condition == "down" then "stopped with code \(.exit)"
      elif $condition == "sick" then "is unhealthy"
      elif $condition == "looping" then "keeps restarting"
      elif $condition == "stale" then "is stopped and not of the build the settings name"
      else "was made and never started" end;
  def anew: .bad = null | .well = null;
  def noted: . // {since: $now, restarts: 0, tried: null, gaveUp: null, told: false, known: false};
  def look($service):
      ($service | condition) as $condition
      | $service.name as $name
      | .incidents[$name] as $before
      | if $condition == "well" then
          .well += [$name]
          | if $before == null then .
            elif $before.known | not then del(.incidents[$name])
            elif $now - ($before.well // $now) >= $wellAfter then
              .over += [$before | {service: $name, since, state, exit, restarts, gaveUp, recovered: $now, until}]
              | del(.incidents[$name])
              | .said += ["\($name) runs again."]
            else .incidents[$name] |= (.well //= $now | .bad = null) end
        elif $condition == "held" then
          ($service | writtenUntil) as $until
          | (if $before.until == $until then .
             else .said += ["\($name) is left as it is until \($until | todate), as stopped-services says."] end)
          # Someone means it so: its restarts count afresh once that time is over.
          | .incidents[$name] = ($before | noted | anew
              | .state = "held" | .exit = null | .until = $until | .known = true | .restarts = 0 | .tried = null | .gaveUp = null | .told = false)
        elif $before == null and ($condition == "left" or $condition == "starting") then .
        elif $condition == "left" then .incidents[$name] |= anew
        elif $condition == "starting" then .incidents[$name].well = null
        else
          (if $condition == "sick" or $condition == "looping" then (if $name == "db" then $dbSick else $sick end) else $down end) as $grace
          | ($before | noted
              | .bad //= $now | .well = null | .why = ($service | why($condition)) | .state = $condition | .until = null
              | .exit = (if $condition == "down" then ($service.exit | tonumber) else null end)) as $incident
          | .incidents[$name] = $incident
          | if $now - $incident.bad < $grace then .
            elif $condition == "stale" or $condition == "unmade" then
              if $incident.told then .
              else .incidents[$name] |= (.told = true | .known = true) | .said += ["\($name) \($incident.why), so only an update or an install starts it."] end
            elif $condition == "down" and $name == "db" then
              if $incident.told then .
              else .incidents[$name] |= (.told = true | .known = true)
                | .said += ["db \($incident.why). The updater does not start the database: whoever stopped it may work on its files, and starts it."] end
            else
              (if $incident.restarts >= $most and $incident.gaveUp == null and $now - $incident.tried >= $grace then
                  .incidents[$name].gaveUp = $now
                  | .said += ["\($name) did not stay up after \($most) restarts. The updater now tries it once an hour."]
                else . end)
              | if $incident.tried == null or $now - $incident.tried >= (if $incident.restarts >= $most then $backoff else $grace end) then
                  (if $condition == "down" then ["start", "Starting it again"] else ["restart", "Restarting it"] end) as [$verb, $doing]
                  | (if $incident.restarts < $most then "restart \($incident.restarts + 1) of \($most)" else "once an hour now" end) as $count
                  | .incidents[$name] |= (.restarts += 1 | .tried = $now | .known = true)
                  | .acts += ["\($verb) \($service.id) \($name)"]
                  | .said += ["\($name) \($incident.why). \($doing) (\($count))."]
                else . end
            end
        end;
  {incidents: ($state.incidents // {}), over: ($state.over // []), refused: $refused, acts: [], well: [],
   # A line that holds nothing is said once.
   said: [$refused[] | . as $line | select(any(($state.refused // [])[]; . == $line) | not)
     | "stopped-services line \"\($line[0:80])\" holds nothing: write a service and a time in seconds since 1970, a week ahead at most."]}
  | if $paused == "1" then .incidents |= map_values(anew)
    else
      reduce $services[] as $service (.; look($service))
      # A service with no container left, as after a wipe, is no trouble any more.
      | .incidents |= with_entries(select(.key as $name | any($services[]; .name == $name)))
    end
  | .over |= map(select($now - .recovered < $kept))
  | {state: {incidents, over, refused, reported: $state.reported},
     # The company hears the state as a word it knows, and the latest twenty troubles at most.
     report: {incidents: ((.over + (.incidents | to_entries
        | map(select(.value.known) | .key as $name | .value | {service: $name, since, state, exit, restarts, gaveUp, recovered: null, until})))
       | sort_by(.since, .service) | .[-20:])},
     said, acts, held: ($heldNow - .well)}
'

# service_containers: the containers of this server, one a line, a service's newest first: its id, service, status, exit
# code, health, restart policy and image. Those made for one command are none of them. Fails when Docker does not say.
service_containers() {
  local ids
  ids=$(docker ps -a --filter "label=com.docker.compose.project=$(compose_project)" --filter label=com.docker.compose.oneoff=False --format '{{.ID}}' 2> /dev/null) || return 1
  [ -n "$ids" ] || return 0
  # shellcheck disable=SC2086 # one word per container
  docker inspect --format '{{.Id}}|{{index .Config.Labels "com.docker.compose.service"}}|{{.State.Status}}|{{.State.ExitCode}}|{{with .State.Health}}{{.Status}}{{end}}|{{.HostConfig.RestartPolicy.Name}}|{{.Config.Image}}' $ids 2> /dev/null
}

# Whether every service is the updater's to stop just now: while the machine takes the data on, or an update changes the
# build. One that only downloads or waits leaves the old build running.
services_paused() {
  [ ! -f "$SERVER_DIR/.env.before-data" ] || return 0
  case "$(take "$CONTROL/status.json" quiet jq -r 'select(.state == "running") | .step' || true)" in
    '' | pull | promise | wait) return 1 ;;
  esac
}

# The services a restore keeps stopped while it swaps the database, or one that could not be undone yet.
stopped_by_restore() {
  if [ -L "$CONTROL/restore-journal.json" ] || [ -e "$CONTROL/restore-journal.json" ]; then
    printf 'app node'
    return 0
  fi
  case "$(take "$CONTROL/restore-status.json" quiet jq -r 'select(.state == "running") | .step' || true)" in
    load | swap | start) printf 'app node' ;;
  esac
}

# hold_services <service>...: services left stopped for a person, until they are seen running well again.
hold_services() {
  printf '%s\n' "$@" >> "$SERVER_DIR/.services-held" || say "Could not note that $* stays stopped."
}

# watch_services: one look at the services, every SERVICES_EVERY seconds however often it is asked. What it saw it notes
# in the server folder, where the app cannot write, and only while there is something to remember.
watch_services() {
  local now notes="$SERVER_DIR/.services.json" held="$SERVER_DIR/.services-held" state containers='' paused='' look report verb id service left
  [ -n "$SERVER_DIR" ] && [ -f "$SERVER_DIR/.env" ] || return 0
  now=$(date +%s)
  [ "$now" -ge "$SERVICES_AT" ] || return 0
  SERVICES_AT=$((now + SERVICES_EVERY))
  if services_paused; then
    paused=1
  else
    containers=$(service_containers) || return 0
  fi
  state=$(jq -c . "$notes" 2> /dev/null || true)
  look=$(jq -nc --argjson now "$now" --argjson state "${state:-null}" --arg containers "$containers" --arg paused "$paused" \
    --arg held "$(cat "$held" 2> /dev/null || true)" --arg restoring "$(stopped_by_restore)" --arg app "$(env_value HORNHOOF_APP_REF)" \
    --arg written "$(cat "$SERVER_DIR/stopped-services" 2> /dev/null || true)" --arg commanding "$(! computer_busy || printf 1)" \
    --arg lead "$([ "$(path_kind)" != lead ] || printf 1)" --arg mode "$(take "$CONTROL/keeper.json" quiet jq -r '.mode // empty' 2> /dev/null || true)" \
    --argjson down "$DOWN_AFTER" --argjson sick "$SICK_AFTER" --argjson dbSick "$DB_SICK_AFTER" --argjson most "$RESTARTS_MOST" \
    --argjson backoff "$RESTART_BACKOFF" --argjson wellAfter "$WELL_AFTER" --argjson kept "$OVER_KEPT" --argjson writtenMost "$WRITTEN_MOST" "$SERVICES_LOOK") || return 1
  # Into the updater's own log only: say would add the lines to the log of an update, which people read as that update's.
  jq -r '.said[]' <<< "$look"
  while read -r verb id service; do
    docker "$verb" "$id" < /dev/null > /dev/null 2>&1 || printf 'Could not %s %s.\n' "$verb" "$service"
  done < <(jq -r '.acts[]' <<< "$look")
  # The report goes to the keeper when it changed, and one that could not be written goes at the next look.
  report=$(jq -c .report <<< "$look")
  if [ "$report" != "$(jq -c '.state.reported // {incidents: []}' <<< "$look")" ] &&
    publish "$CONTROL/services.json" over printf '%s\n' "$report"; then
    look=$(jq -c '.state.reported = .report' <<< "$look")
  fi
  if jq -e '.state | .incidents == {} and .over == [] and .refused == [] and (.reported.incidents // []) == []' <<< "$look" > /dev/null; then
    rm -f "$notes"
  else
    jq -c .state <<< "$look" > "$notes.new" && mv "$notes.new" "$notes"
  fi
  left=$(jq -r '.held[]' <<< "$look")
  if [ -n "$left" ]; then printf '%s\n' "$left" > "$held"; else rm -f "$held"; fi
}
