# Files of a task. An agent hands in a picture and an mp3 and puts them on the task, the card's addresses give them, the
# captain attaches a PDF, the next agent takes it, a member reads the task's files and not a talk's.
. "$(dirname "${BASH_SOURCE[0]}")/../lib.sh"
run walk-files 4g
# A one-pixel picture and two seconds of silent MPEG frames (128 kbit, 44.1 kHz), made with the shell alone.
docker exec walk-files sh -c "echo iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg== | base64 -d > /tmp/cover.png && for i in \$(seq 77); do printf '\\377\\373\\220\\144'; head -c 413 /dev/zero; done > /tmp/theme.mp3"
docker exec -i walk-files node --input-type=module - < "$WALKS/files/steps.mjs"
