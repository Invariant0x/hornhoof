// Task-only Android handoff. A browser-selected file becomes a local JPEG;
// an Android share intent is submitted only after a separate review.
import { useRef, useState } from "react";
import { ImagePlus, Share2, X } from "lucide-react";
import { Button, Notice, Field } from "#controls";
import { useCopy } from "#locale";
import { copy } from "./copy";
import type { Operation } from "./client";
import s from "./phones.module.css";

async function jpeg(file: File) {
  if (!["image/jpeg", "image/png", "image/webp"].includes(file.type) || file.size > 12 * 1024 * 1024)
    throw Error();
  const image = await createImageBitmap(file);
  const canvas = document.createElement("canvas");
  try {
    const scale = Math.min(1, 1920 / Math.max(image.width, image.height));
    canvas.width = Math.max(1, Math.round(image.width * scale));
    canvas.height = Math.max(1, Math.round(image.height * scale));
    const ctx = canvas.getContext("2d", { alpha: false });
    if (!ctx) throw Error();
    ctx.fillStyle = "#ffffff";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(image, 0, 0, canvas.width, canvas.height);
    for (const quality of [0.9, 0.75, 0.6]) {
      const data = canvas.toDataURL("image/jpeg", quality).split(",")[1];
      if (data && data.length <= 2 * 1024 * 1024) return data;
    }
    throw Error();
  } finally {
    canvas.width = 0;
    canvas.height = 0;
    image.close();
  }
}

function hasDisallowedControl(text: string): boolean {
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if ((code < 32 && code !== 9 && code !== 10 && code !== 13) || (code >= 0x7f && code <= 0x9f)) {
      return true;
    }
  }
  return false;
}

/** The text as the person left it: it is kept outside the screen of the phone, which ends with any break. */
export type Words = { text: string; edit: (text: string) => void };

export function Draft({
  text,
  edit,
  send,
  disabled,
}: Words & {
  send: (op: Operation) => Promise<boolean>;
  disabled: boolean;
}) {
  const [photo, setPhoto] = useState<string>();
  const [loading, setLoading] = useState(false);
  const [failed, fail] = useState(false);
  const [review, check] = useState(false);
  const picker = useRef<HTMLInputElement>(null);
  const t = useCopy(copy);
  const blocked = disabled || loading;
  const valid = (!!text.trim() || !!photo) && text.length <= 3000 && !hasDisallowedControl(text);
  async function attach(file: File) {
    setLoading(true);
    fail(false);
    setPhoto(undefined);
    try {
      setPhoto(await jpeg(file));
    } catch {
      fail(true);
    } finally {
      setLoading(false);
    }
  }
  return (
    <section className={s.draft} aria-label={t.draftTitle}>
      <strong>{t.draftTitle}</strong>
      <Field
        multiline
        className={s.typing}
        label={t.draftText}
        rows={4}
        autoComplete="off"
        spellCheck={false}
        value={text}
        readOnly={review || blocked}
        onChange={(e) => edit(e.target.value)}
        hint={<span data-limit={text.length > 3000}>{text.length} / 3000</span>}
      />
      <input
        type="file"
        accept="image/jpeg,image/png,image/webp"
        disabled={blocked || review}
        hidden
        ref={picker}
        onChange={(e) => {
          const file = e.target.files?.[0];
          e.target.value = "";
          if (file) void attach(file);
        }}
      />
      {photo ? (
        <div className={s.preview}>
          <img src={"data:image/jpeg;base64," + photo} alt={t.selected} />
          {!review && (
            <Button
              variant="ghost"
              disabled={disabled}
              aria-label={t.remove}
              onClick={() => setPhoto(undefined)}
            >
              <X />
            </Button>
          )}
        </div>
      ) : (
        !review && (
          <Button disabled={blocked} onClick={() => picker.current?.click()}>
            <ImagePlus />
            {t.picture}
          </Button>
        )
      )}
      {photo && <p>{t.photoHint}</p>}
      <Notice error>{failed && t.photo}</Notice>
      {review ? (
        <>
          <p>{t.shareHint}</p>
          <div className={s.row}>
            <Button disabled={blocked} onClick={() => check(false)}>
              {t.edit}
            </Button>
            <Button
              variant="primary"
              disabled={blocked || !valid}
              onClick={async () => {
                if (await send({ kind: "draft", text, photo })) {
                  check(false);
                  setPhoto(undefined);
                }
              }}
            >
              <Share2 />
              {t.openDraft}
            </Button>
          </div>
        </>
      ) : (
        <Button disabled={blocked || !valid} onClick={() => check(true)}>
          {t.review}
        </Button>
      )}
    </section>
  );
}
