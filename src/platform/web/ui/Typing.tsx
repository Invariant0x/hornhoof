import { useCopy, type Copy } from "#locale";
import s from "./typing.module.css";

const words: Copy<{ writing: string }> = { en: { writing: "Writing" }, ru: { writing: "Пишет" }, "pt-BR": { writing: "Escrevendo" } };

/** Somebody is at an answer: three running dots, a line high, to stand in that chat's own message bubble. Its live
 * region tells it once, as it appears. */
export function Typing() {
  const t = useCopy(words);
  return (
    <span className={s.typing}>
      <span className={s.dots} aria-hidden>
        <i />
        <i />
        <i />
      </span>
      <span className={s.said}>{t.writing}</span>
    </span>
  );
}
