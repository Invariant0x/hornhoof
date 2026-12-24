import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api } from "#api";
import { Button, Notice, Select, Loading } from "#controls";
import { useCopy, useLocale } from "#locale";
import type { Directory, Feature } from "@contract";
import type { InboxController, InboxLetter, InboxPage } from "./delivery";
import { split } from "../../../team-log/ui/web";
import { inboxCopy, type InboxCopy } from "./locale";
import styles from "./view.module.css";

export {
  createInbox,
  resolveBinding,
  resolveRecipient,
  sameBinding,
  validateHierarchy,
  type ActiveLeaseSummary,
  type Binding,
  type ConversationTurn,
  type DeliverRequest,
  type DeliveryKind,
  type DeliveryState,
  type HierarchyCheck,
  type HistoryEntry,
  type InboxController,
  type InboxLetter,
  type InboxOptions,
  type InboxPage,
  type InboxParty,
  type MailboxStatus,
  type QueuedDeliveryError,
  type ResolvedBinding,
  type RouteResult,
} from "./delivery";

export type InboxProps = Partial<Feature> & {
  directory?: Directory;
  recipientId?: string;
  inbox?: InboxController;
  paused?: boolean;
};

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
  return new Date(parsed).toLocaleTimeString(language, { hour: "2-digit", minute: "2-digit" });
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
  endpoint = "/api/shared/inbox",
  directory,
  recipientId,
  inbox,
}: InboxProps) {
  const copy = useCopy(inboxCopy);
  const { language } = useLocale();
  const agents = useMemo(
    () => (directory?.members ?? []).filter((m) => m.kind === "agent"),
    [directory],
  );
  const [selectedId, setSelectedId] = useState<string>(() => recipientId ?? agents[0]?.id ?? "");
  const activeId = recipientId ?? selectedId;

  useEffect(() => {
    if (recipientId !== undefined) return;
    if (!selectedId && agents[0]) setSelectedId(agents[0].id);
    else if (selectedId && agents.length > 0 && !agents.some((a) => a.id === selectedId)) {
      setSelectedId(agents[0]?.id ?? "");
    }
  }, [agents, recipientId, selectedId]);

  const [data, setData] = useState<InboxPage | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const request = useRef(0);

  const base = endpoint.replace(/\/+$/, "");
  const fetchPage = useCallback(
    async (id: string, before?: string): Promise<InboxPage> => {
      if (inbox) return inbox.page(id, { before, limit: PAGE_LIMIT, queue: true });
      const params = new URLSearchParams({ limit: String(PAGE_LIMIT), queue: "true" });
      if (before) params.set("before", before);
      return api<InboxPage>(`${base}/${encodeURIComponent(id)}/page?${params.toString()}`);
    },
    [base, inbox],
  );

  const load = useCallback(
    async (before?: string) => {
      const serial = ++request.current;
      if (!activeId) {
        setData(null);
        setError(null);
        return;
      }
      setLoading(true);
      setError(null);
      try {
        const next = await fetchPage(activeId, before);
        if (serial !== request.current) return;
        setData((prev) =>
          before && prev && prev.recipientId === activeId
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
    [activeId, fetchPage, copy.loadError],
  );

  useEffect(() => {
    setData(null);
    void load();
    return () => { request.current++; };
  }, [load]);

  useEffect(() => {
    if (!inbox || !activeId) return;
    return inbox.subscribe((changedId) => {
      if (changedId === activeId) void load();
    });
  }, [activeId, inbox, load]);

  const lastLetter = data?.letters[data.letters.length - 1];
  const showSelect = recipientId === undefined && agents.length > 1;

  return (
    <section className={styles.root} aria-label={copy.title}>
      {showSelect && (
        <Select
          className={styles.pick} aria-label={copy.selectAgent} value={activeId} onChange={setSelectedId}
          options={agents.map((agent) => ({ value: agent.id, label: agent.name }))} />
      )}
      {!activeId && <p className={styles.empty}>{copy.emptyDirectory}</p>}
      {error && <Notice error>{error}</Notice>}
      {activeId && loading && !data && <Loading text={copy.loading} />}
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
