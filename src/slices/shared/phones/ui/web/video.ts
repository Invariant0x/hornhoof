// The H.264 of a phone (Annex B) decoded as it comes (WebCodecs). Every picture is decoded, only the newest is drawn.

/** Where the next start code begins at or after `from`, and where its unit begins. */
function startCode(data: Uint8Array, from: number) {
  for (let i = from; i + 2 < data.length; i++)
    if (!data[i] && !data[i + 1] && data[i + 2] === 1)
      return { at: i > 0 && !data[i - 1] ? i - 1 : i, unit: i + 3 };
}
function joined(a: Uint8Array, b: Uint8Array) {
  const out = new Uint8Array(a.length + b.length);
  out.set(a);
  out.set(b, a.length);
  return out;
}

/** Gathers the units of one picture (with the parameters before it); a unit is whole when the next one starts. */
export function pictures(picture: (data: Uint8Array, key: boolean, codec?: string) => void) {
  let rest: Uint8Array = new Uint8Array();
  let before: Uint8Array = new Uint8Array();
  let codec: string | undefined;
  return (bytes: Uint8Array) => {
    rest = joined(rest, bytes);
    let here = startCode(rest, 0);
    while (here) {
      const next = startCode(rest, here.unit);
      if (!next) break;
      const type = rest[here.unit]! & 31;
      const unit = rest.subarray(here.at, next.at);
      if (type === 7)
        codec =
          "avc1." +
          [...rest.subarray(here.unit + 1, here.unit + 4)].map((b) => b.toString(16).padStart(2, "0")).join("");
      if (type === 1 || type === 5) {
        picture(joined(before, unit), type === 5, codec);
        before = new Uint8Array();
      } else if (type !== 9) before = joined(before, unit);
      here = next;
    }
    if (here) rest = rest.slice(here.at);
  };
}

type Reader = { read: () => Promise<{ done: boolean; value?: Uint8Array }>; cancel: () => Promise<void> };

/**
 * Draws the video on `canvas` until it ends or breaks. `true`: at least one picture was shown, so another video may be
 * asked for; `false`: this browser or this phone cannot do it.
 */
export async function draw(body: Reader, canvas: HTMLCanvasElement, shown: () => void) {
  let newest: VideoFrame | undefined;
  let drawing = 0;
  let count = 0;
  let painted = false;
  let broken = false;
  let configured = "";
  const paint = () => {
    drawing = 0;
    if (!newest) return;
    canvas.width = newest.displayWidth;
    canvas.height = newest.displayHeight;
    canvas.getContext("2d")?.drawImage(newest, 0, 0);
    newest.close();
    newest = undefined;
    if (!painted) shown();
    painted = true;
  };
  const decoder = new VideoDecoder({
    output: (frame) => {
      count++;
      newest?.close();
      newest = frame;
      drawing ||= requestAnimationFrame(paint);
    },
    error: () => {
      broken = true;
      // A still screen sends nothing to wake the reading.
      void body.cancel().catch(() => {});
    },
  });
  let time = 0;
  let keyed = false;
  const feed = pictures((data, key, codec) => {
    if (codec && codec !== configured) {
      decoder.configure({ codec, optimizeForLatency: true });
      configured = codec;
      keyed = false;
    }
    if (key) keyed = true;
    // A decoder starts with a whole picture.
    if (configured && keyed)
      decoder.decode(new EncodedVideoChunk({ type: key ? "key" : "delta", timestamp: time++, data }));
  });
  try {
    while (!broken) {
      const { done, value } = await body.read();
      if (done || !value) break;
      feed(value);
    }
  } catch {
    // A dropped stream or bytes that are not video: the caller decides what comes next.
  } finally {
    cancelAnimationFrame(drawing);
    newest?.close();
    if (decoder.state !== "closed") decoder.close();
  }
  return count > 0;
}
