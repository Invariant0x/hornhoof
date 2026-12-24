// xterm treats escapes as instructions. Keep only printable text from host data,
// including when a control sequence spans several V2 frames.
export function decoder() {
  let state: "plain" | "esc" | "csi" | "string" | "stringEsc" = "plain";
  return (data: string) => {
    let result = "";
    for (const ch of data) {
      const cp = ch.charCodeAt(0);
      if (state === "string" || state === "stringEsc") {
        if (cp === 7 || cp === 0x9c || (state === "stringEsc" && ch === "\\")) state = "plain";
        else state = cp === 27 ? "stringEsc" : "string";
      } else if (cp === 27) state = "esc";
      else if (cp === 0x9b || (state === "esc" && ch === "[")) state = "csi";
      else if ([0x90, 0x98, 0x9d, 0x9e, 0x9f].includes(cp) || (state === "esc" && "]PX^_".includes(ch)))
        state = "string";
      else if (state === "esc" || state === "csi") {
        if (cp >= (state === "csi" ? 64 : 48) && cp <= 126) state = "plain";
      } else if (ch === "\n") result += "\n";
      else if (ch === "\t") result += "    ";
      else if (!/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u.test(ch)) result += ch;
    }
    return result;
  };
}

export function line(value: string) {
  return decoder()(value).replaceAll("\n", " ").trim();
}

// Mouse tracking and its encodings: once a CLI asks for them xterm sends the wheel and the clicks to the
// application (which the mirror never answers) and stops scrolling its own history and selecting text.
const mouseModes = new Set([9, 1000, 1001, 1002, 1003, 1005, 1006, 1015, 1016]);
const longest = 40;

/** Drops the mouse modes from `ESC [ ? … h|l` and passes every other byte as it came, also when a request is split between reads. */
export function mouseFree() {
  let held = "";
  const free = (data: string) => {
    const text = held + data;
    held = "";
    let out = "";
    let i = 0;
    while (i < text.length) {
      const at = text.indexOf("\x1b", i);
      if (at < 0) return out + text.slice(i);
      out += text.slice(i, at);
      // An escape that may still become `ESC [ ?` at the end of the read waits for the next one.
      const rest = text.slice(at);
      if (rest.length < 3 && "\x1b[?".startsWith(rest)) {
        held = rest;
        return out;
      }
      if (!rest.startsWith("\x1b[?")) {
        out += "\x1b";
        i = at + 1;
        continue;
      }
      let end = 3;
      while (end < rest.length && end < longest && rest.charCodeAt(end) >= 0x20 && rest.charCodeAt(end) <= 0x3f) end++;
      if (end >= rest.length && rest.length < longest) {
        held = rest;
        return out;
      }
      const final = rest[end] ?? "";
      const body = rest.slice(3, end);
      const sequence = rest.slice(0, end + 1);
      if ((final === "h" || final === "l") && /^[0-9;]*$/.test(body)) {
        const keep = body.split(";").filter((n) => n !== "" && !mouseModes.has(Number(n)));
        if (keep.length === body.split(";").filter((n) => n !== "").length) out += sequence;
        else if (keep.length) out += `\x1b[?${keep.join(";")}${final}`;
      } else out += sequence;
      i = at + sequence.length;
    }
    return out;
  };
  free.reset = () => {
    held = "";
  };
  return free;
}
