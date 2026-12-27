# Files of a task. An agent hands in a picture and an mp3 by its line, the card's addresses give them, the captain
# attaches a PDF, the next agent takes it, a member reads the task's files and not a talk's.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
run walk-files 1600m
docker exec -d walk-files sh -c 'node /stand/model.mjs /stand/files/stub.mjs >>/data/stub.log 2>&1'
sleep 2
docker exec -i walk-files node --input-type=module - "http://$(ip walk-files):8765/v1" < "$WALKS/files/steps.mjs"
