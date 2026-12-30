// F08.2 · the host's side of the bridge chat's voice reply: one upload, one letter whose text is the marker, the same
// road as a typed reply, a retry after a refusal that neither uploads again nor changes the letter, and the thread
// the upload and the player share with the Communications centre.
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { LocaleProvider } from "#locale";
import { bridgeBody, voiceTo } from "./bridgeVoice";

const ref = { id: "b".repeat(32), name: "voice-20261221-021500.webm", type: "audio/webm", size: 4096 };
const MARK = "[[hh-file:" + ref.id + ":4096:audio%2Fwebm:voice-20261221-021500.webm]]";
const recording = () => new File(["sound"], ref.name, { type: "audio/webm" });

function setup(over: Partial<Parameters<typeof voiceTo>[0]> = {}) {
  const upload = vi.fn(async (_thread: string, _file: File) => ref);
  const reply = vi.fn(async (_id: string, _text: string, _log: unknown[]) => "agent answer");
  const send = voiceTo({ reply, upload, ...over });
  return { upload, reply, send };
}

/** A recording whose first send is refused (by the upload or by the reply) with this message. */
async function refusedOnce(which: "upload" | "reply", message: string) {
  const rig = setup();
  rig[which].mockRejectedValueOnce(new Error(message));
  const file = recording();
  await expect(rig.send("kai", file, [])).rejects.toThrow(message);
  return { ...rig, file };
}

describe("a voice reply of the bridge chat", () => {
  it("goes up once to the thread of the dialog, forwards the receipt callback, and is one letter whose whole text is the file's marker", async () => {
    const { upload, reply, send } = setup();
    const file = recording();
    const told = vi.fn();
    const out = await send("kai", file, [{ who: "mira", body: "hi" }], told);
    expect(upload).toHaveBeenCalledTimes(1);
    expect(upload).toHaveBeenCalledWith("direct:kai", file);
    expect(reply).toHaveBeenCalledTimes(1);
    expect(reply).toHaveBeenCalledWith("kai", MARK, [{ who: "mira", body: "hi" }], told);
    expect(out).toEqual({ body: MARK, answer: "agent answer" });
  });

  it("after a refusal a retry sends the same letter and does not upload the recording again", async () => {
    const { upload, reply, send, file } = await refusedOnce("reply", "model busy");
    const out = await send("kai", file, []);
    expect(upload).toHaveBeenCalledTimes(1);
    expect(reply).toHaveBeenCalledTimes(2);
    expect(reply.mock.calls[0]?.[1]).toBe(MARK);
    expect(reply.mock.calls[1]?.[1]).toBe(MARK);
    expect(out.answer).toBe("agent answer");
  });

  it("a refused upload leaves nothing held: the retry uploads and no reply was sent before", async () => {
    const { upload, reply, send, file } = await refusedOnce("upload", "too large");
    expect(reply).not.toHaveBeenCalled();
    await send("kai", file, []);
    expect(upload).toHaveBeenCalledTimes(2);
    expect(reply).toHaveBeenCalledTimes(1);
  });

  it("once answered, the recording is forgotten: the same file sent again is a new letter", async () => {
    const { upload, send } = setup();
    const file = recording();
    await send("kai", file, []);
    await send("kai", file, []);
    expect(upload).toHaveBeenCalledTimes(2);
  });

  it("is played from the thread the Communications centre uses for that person", () => {
    const Body = bridgeBody;
    const out = renderToStaticMarkup(
      <LocaleProvider initial="en">
        <Body body={MARK} agentId="kai" />
      </LocaleProvider>,
    );
    expect(out).toContain("<audio");
    expect(out).toMatch(/src="[^"]*direct%3Akai\/media\/b{32}"/);
    expect(out).not.toContain("hh-file");
  });

});
