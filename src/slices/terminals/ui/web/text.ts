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
