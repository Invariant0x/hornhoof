import { useCallback, useEffect, useRef, useState } from "react";
import type { Feature } from "@contract";
import { Button, Notice, Loading, clockTime } from "#controls";
import { useCopy, useLocale } from "#locale";
import type { InboxController, InboxLetter, InboxPage } from "./delivery";
import { split } from "../../../team-log/ui/web";
import { inboxCopy, type InboxCopy } from "./locale";
import styles from "./view.module.css";

export type InboxProps = Partial<Feature> & { recipientId?: string; inbox?: InboxController };

const PAGE_LIMIT = 20;

function mergeUniqueLetters(
  prev: readonly InboxLetter[],
  next: readonly InboxLetter[],
): InboxLetter[] {
  const seen = new Set(prev.map((l) => l.id));
  const merged = [...prev];
  for (const letter of next) {
    if (!seen.has(letter.id)) {
      seen.add(letter.id);
      merged.push(letter);
    }
  }
  return merged;
}

export function formatTime(iso: string, language: string): string {
  const parsed = Date.parse(iso);
  if (Number.isNaN(parsed)) return iso;
  return clockTime(parsed, language);
}

/** Where a letter comes from: the chat with a person, the lounge, a group; otherwise the source's own name. */
function fromWhere(copy: InboxCopy, letter: InboxLetter): string {
  if (letter.scope === "group:crew") return copy.from.lounge;
  if (letter.scope.startsWith("group:")) return copy.from.group;
  return letter.scope.startsWith("direct:") ? copy.from.chat : letter.source;
}

/** A waiting letter is told in words: its text, then the names of its files. */
export function waitingWords(body: string) {
  const { text, files } = split(body);
  return [text, ...files.map((f) => f.name)].filter(Boolean).join("\n");
}

export default function InboxView({
  recipientId = "",
  inbox,
}: InboxProps) {
  const copy = useCopy(inboxCopy);
  const { language } = useLocale();
  const [data, setData] = useState<InboxPage | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const request = useRef(0);

  const load = useCallback(
    async (before?: string) => {
      if (!inbox || !recipientId) return;
      const serial = ++request.current;
      setLoading(true);
      setError(null);
      try {
        const next = await inbox.page(recipientId, { before, limit: PAGE_LIMIT, queue: true });
        if (serial !== request.current) return;
        setData((prev) =>
          before && prev && prev.recipientId === recipientId
            ? { ...next, letters: mergeUniqueLetters(prev.letters, next.letters) }
            : next,
        );
      } catch (err) {
        if (serial !== request.current) return;
        setError(err instanceof Error ? err.message : copy.loadError);
      } finally {
        if (serial === request.current) setLoading(false);
      }
    },
    [recipientId, inbox, copy.loadError],
  );

  useEffect(() => {
    setData(null);
    void load();
    return () => { request.current++; };
  }, [load]);

  useEffect(() => {
    if (!inbox) return;
    return inbox.subscribe((changedId) => {
      if (changedId === recipientId) void load();
    });
  }, [recipientId, inbox, load]);

  const lastLetter = data?.letters[data.letters.length - 1];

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
                <span className={styles.sender}>{letter.sender.name}</span>
                <span>{fromWhere(copy, letter)}</span>
                {letter.deliveryState === "claimed" && <span className={styles.reading}>{copy.reading}</span>}
                <time dateTime={letter.receivedAt}>{formatTime(letter.receivedAt, language)}</time>
              </div>
              <p className={styles.text}>{waitingWords(letter.text)}</p>
            </li>
          ))}
        </ul>
      )}
      {data?.more && lastLetter && (
        <div className={styles.pager}>
          <Button variant="secondary" disabled={loading} onClick={() => void load(lastLetter.id)}>
            {copy.loadMore}
          </Button>
        </div>
      )}
    </section>
  );
}
