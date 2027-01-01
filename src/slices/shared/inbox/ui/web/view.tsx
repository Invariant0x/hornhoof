import { useCallback, useEffect, useRef, useState } from "react";
import type { Feature } from "@contract";
import { Button, Notice, Loading, clockTime } from "#controls";
import { useCopy, useLocale } from "#locale";
import { unreadBox, type Letter, type Letters } from "./box";
import { letterWords } from "../../../team-log/ui/web";
import { inboxCopy, type InboxCopy } from "./locale";
import styles from "./view.module.css";

export type InboxProps = Partial<Feature> & { recipientId?: string; revision?: string };



/** Where a letter comes from: a group it was written to, a person's chat, else the colleague's own letter. */
function fromWhere(copy: InboxCopy, letter: Letter): string {
  const { to } = letter;
  if (to.includes("group:crew")) return copy.from.lounge;
  if (to.some((r) => r.startsWith("group:"))) return copy.from.group;
  return letter.from.kind === "person" ? copy.from.chat : "";
}

export default function InboxView({ recipientId = "", revision }: InboxProps) {
  const copy = useCopy(inboxCopy);
  const { language } = useLocale();
  const [data, setData] = useState<Letters | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const request = useRef(0);

  const load = useCallback(
    async (before?: number) => {
      if (!recipientId) return;
      const serial = ++request.current;
      setLoading(true);
      setError(null);
      try {
        const next = await unreadBox(recipientId, before);
        if (serial !== request.current) return;
        // An earlier page goes before what is shown.
        setData((prev) => (before && prev ? { more: next.more, letters: [...next.letters, ...prev.letters] } : next));
      } catch (err) {
        if (serial !== request.current) return;
        setError(err instanceof Error ? err.message : copy.loadError);
      } finally {
        if (serial === request.current) setLoading(false);
      }
    },
    [recipientId, copy.loadError],
  );

  useEffect(() => setData(null), [recipientId]);
  useEffect(() => {
    void load();
    return () => { request.current++; };
  }, [load, revision]);

  const oldest = data?.letters[0];

  return (
    <section className={styles.root} aria-label={copy.title}>
      {data && error && <Notice error>{error}</Notice>}
      {!data && (loading || error) && <Loading text={copy.loading} error={!loading && error} onRetry={() => void load()} />}
      {data && data.letters.length === 0 && <p className={styles.empty}>{copy.emptyLetters}</p>}
      {data && data.letters.length > 0 && (
        <ul className={styles.list}>
          {data.letters.map((letter) => (
            <li key={letter.id} className={styles.item}>
              <div className={styles.meta}>
                <span className={styles.sender}>{letter.from.name}</span>
                <span>{fromWhere(copy, letter)}</span>
                <time dateTime={new Date(letter.at).toISOString()}>{clockTime(letter.at, language)}</time>
              </div>
              <p className={styles.text}>{letterWords(letter.text)}</p>
            </li>
          ))}
        </ul>
      )}
      {data?.more && oldest && (
        <div className={styles.pager}>
          <Button variant="secondary" disabled={loading} onClick={() => void load(oldest.at)}>
            {copy.loadMore}
          </Button>
        </div>
      )}
    </section>
  );
}
