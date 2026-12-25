// Each mark is one bash line with the agent's own files line.
const curl = 'curl -sS --fail-with-body -H "Authorization: Bearer $HORNHOOF_FILES_LINE"';
// A one-pixel picture and two seconds of silent MPEG frames (128 kbit, 44.1 kHz), made with the shell alone.
const make = `echo iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg== | base64 -d > cover.png && for i in $(seq 77); do printf '\\377\\373\\220\\144'; head -c 413 /dev/zero; done > theme.mp3`;
const commands = {
  "HAND-IN-FILES": `${make} && ${curl} --data-binary @cover.png "$HORNHOOF_FILES/put?name=cover.png" && echo && ${curl} --data-binary @theme.mp3 "$HORNHOOF_FILES/put?name=theme.mp3"; echo " PUT exit $?"`,
  "TAKE-FILES": `echo "LIST $(${curl} "$HORNHOOF_FILES")"; ${curl} -o got.pdf "$HORNHOOF_FILES/get?id=brief.pdf"; echo "GET exit $?"; sha256sum got.pdf`,
};
export default (said) => commands[Object.keys(commands).find((mark) => said.includes(mark))];
