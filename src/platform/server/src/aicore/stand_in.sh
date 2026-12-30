#!/bin/sh
# Stands in for the core's program in the tests of the link: `--data-dir <folder>`, one request per line.
folder=$2
echo start >>"$folder/starts"
env >"$folder/env"
protocol=1
[ -f "$folder/protocol" ] && read -r protocol <"$folder/protocol"

result() { printf '{"v":1,"id":"%s","result":%s}\n' "$1" "$2"; }

while IFS= read -r line; do
  id=${line##*\"id\":\"}
  id=${id%%\"*}
  op=${line##*\"op\":\"}
  op=${op%%\"*}
  case $line in
  *'"id":"core-'*) printf '{"v":1,"event":"answered","body":%s}\n' "$line" ;;
  *)
    case $op in
    core.info) [ -f "$folder/silent" ] || result "$id" "{\"protocol\":$protocol}" ;;
    agent.list)
      agents='[]'
      [ -f "$folder/agents" ] && read -r agents <"$folder/agents"
      result "$id" "{\"agents\":$agents}"
      ;;
    terminal.watch)
      agent=${line##*\"agent_id\":\"}
      agent=${agent%%\"*}
      result "$id" "{\"watch_id\":\"watch-$agent\",\"agent_id\":\"$agent\",\"session_id\":\"p1\",\"state\":\"ready\",\"reason\":null}"
      ;;
    core.rest)
      echo "$line" >>"$folder/rests"
      resting=true
      [ -f "$folder/rest" ] && read -r resting <"$folder/rest"
      result "$id" "{\"resting\":$resting}"
      ;;
    core.pause | core.resume)
      echo "$op" >>"$folder/pauses"
      if [ -f "$folder/refuses-pause" ]; then
        printf '{"v":1,"id":"%s","error":{"code":"failed","message":"no","retryable":false}}\n' "$id"
      else
        result "$id" '{}'
      fi
      ;;
    echo) result "$id" "$line" ;;
    hold) held=$id ;;
    release)
      result "$id" '"second"'
      result "$held" '"first"'
      ;;
    refuse) printf '{"v":1,"id":"%s","error":{"code":"busy","message":"later","retryable":true}}\n' "$id" ;;
    emit)
      file=${line##*\"file\":\"}
      cat "$folder/${file%%\"*}"
      result "$id" '{}'
      ;;
    die) exit 1 ;;
    deaf)
      result "$id" '{}'
      exec sleep 600
      ;;
    esac
    ;;
  esac
done
echo end >>"$folder/ended"
