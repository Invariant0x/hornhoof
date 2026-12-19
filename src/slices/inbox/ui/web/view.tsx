import { useCallback, useEffect, useMemo, useState } from "react";
import { api } from "#api";
import { Badge, Button, Notice } from "#controls";
import { useCopy } from "#locale";
import type { Directory, Feature } from "@contract";
import {
  type InboxController,
  type InboxLetter,
  type InboxPage,
} from "./delivery";
import { inboxCopy } from "./locale";
import styles from "./view.module.css";

export {
  createInbox,
  resolveBinding,
  resolveRecipient,
  validateHierarchy,
  type AbandonResult,
  type ActiveLeaseSummary,
  type Binding,
  type BlockedBatch,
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
  type ResolvedBinding,
  type ResumeResult,
  type RouteResult,
} from "./delivery";

export type InboxProps = Partial<Feature> & {
  directory?: Directory;
  recipientId?: string;
  inbox?: InboxController;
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

function formatTime(iso: string): string {
  const parsed = Date.parse(iso);
  if (Number.isNaN(parsed)) return iso;
  return new Date(parsed).toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
  });
}

export default function InboxView({
  endpoint = "/api/workspace/inbox",
  directory,
  recipientId,
  inbox,
}: InboxProps) {
  const copy = useCopy(inboxCopy);
  const agents = useMemo(
    () => (directory?.members ?? []).filter((m) => m.kind === "agent"),
    [directory],
  );
  const [selectedId, setSelectedId] = useState<string>(
    () => recipientId ?? agents[0]?.id ?? "",
  );
  const activeId = recipientId ?? selectedId;

  useEffect(() => {
    if (recipientId !== undefined) return;
    if (!selectedId && agents[0]) {
      setSelectedId(agents[0].id);
    } else if (
      selectedId &&
      agents.length > 0 &&
      !agents.some((a) => a.id === selectedId)
    ) {
      setSelectedId(agents[0]?.id ?? "");
    }
  }, [agents, recipientId, selectedId]);

  const [data, setData] = useState<InboxPage | null>(null);
  const [loading, setLoading] = useState(false);
  const [busyAction, setBusyAction] = useState<
    null | "read" | "resume" | "abandon"
  >(null);
  const [error, setError] = useState<string | null>(null);

  const base = endpoint.replace(/\/+$/, "");

  const fetchPage = useCallback(
    async (id: string, before?: string): Promise<InboxPage> => {
      if (inbox) {
        return inbox.page(id, { before, limit: PAGE_LIMIT });
      }
      const params = new URLSearchParams({ limit: String(PAGE_LIMIT) });
      if (before) params.set("before", before);
      return api<InboxPage>(
        `${base}/${encodeURIComponent(id)}/page?${params.toString()}`,
      );
    },
    [base, inbox],
  );

  const load = useCallback(
    async (before?: string) => {
      if (!activeId) {
        setData(null);
        setError(null);
        return;
      }
      setLoading(true);
      setError(null);
      try {
        const next = await fetchPage(activeId, before);
        setData((prev) =>
          before && prev && prev.recipientId === activeId
            ? { ...next, letters: mergeUniqueLetters(prev.letters, next.letters) }
            : next,
        );
      } catch (err) {
        setError(
          err instanceof Error ? err.message : "Не удалось загрузить почтовый ящик",
        );
      } finally {
        setLoading(false);
      }
    },
    [activeId, fetchPage],
  );

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (!inbox || !activeId) return;
    return inbox.subscribe((changedId) => {
      if (changedId === activeId) {
        void load();
      }
    });
  }, [activeId, inbox, load]);

  const handleMarkRead = useCallback(
    async (opts: { all?: boolean; ids?: string[] }) => {
      if (!activeId || busyAction) return;
      setBusyAction("read");
      setError(null);
      try {
        if (inbox) {
          await inbox.markRead(activeId, opts);
        } else {
          await api(`${base}/${encodeURIComponent(activeId)}/read`, {
            method: "POST",
            body: JSON.stringify({
              all: Boolean(opts.all),
              ids: opts.ids ?? [],
            }),
          });
        }
        await load();
      } catch (err) {
        setError(
          err instanceof Error ? err.message : "Не удалось отметить прочтение",
        );
      } finally {
        setBusyAction(null);
      }
    },
    [activeId, base, busyAction, inbox, load],
  );

  const handleResume = useCallback(async () => {
    if (!activeId || busyAction) return;
    setBusyAction("resume");
    setError(null);
    try {
      if (inbox) {
        await inbox.resume(activeId);
      } else {
        await api(`${base}/${encodeURIComponent(activeId)}/resume`, {
          method: "POST",
          body: JSON.stringify({ approved: true }),
        });
      }
      await load();
    } catch (err) {
      setError(
        err instanceof Error ? err.message : "Не удалось возобновить обработку",
      );
    } finally {
      setBusyAction(null);
    }
  }, [activeId, base, busyAction, inbox, load]);

  const handleAbandon = useCallback(async () => {
    if (!activeId || busyAction) return;
    setBusyAction("abandon");
    setError(null);
    try {
      if (inbox) {
        await inbox.abandon(activeId);
      } else {
        await api(`${base}/${encodeURIComponent(activeId)}/abandon`, {
          method: "POST",
          body: JSON.stringify({ approved: true }),
        });
      }
      await load();
    } catch (err) {
      setError(
        err instanceof Error
          ? err.message
          : "Не удалось снять пакет без повтора",
      );
    } finally {
      setBusyAction(null);
    }
  }, [activeId, base, busyAction, inbox, load]);

  const activeAgent = agents.find((a) => a.id === activeId);
  const lastLetter = data?.letters[data.letters.length - 1];

  return (
    <section className={styles.root} aria-label={copy.title}>
      <header className={styles.header}>
        <div className={styles.heading}>
          <h3 className={styles.title}>
            {activeAgent ? `${activeAgent.name} · ${activeAgent.role}` : copy.title}
          </h3>
          {data && <Badge>{copy.status[data.status]}</Badge>}
        </div>
        <div className={styles.actions}>
          {recipientId === undefined && agents.length > 1 && (
            <select
              className={styles.select}
              aria-label={copy.selectAgent}
              value={activeId}
              onChange={(e) => setSelectedId(e.target.value)}
            >
              {agents.map((agent) => (
                <option key={agent.id} value={agent.id}>
                  {agent.name}
                </option>
              ))}
            </select>
          )}
          {activeId && (
            <>
              <Button
                variant="ghost"
                disabled={loading || busyAction !== null}
                onClick={() => void load()}
              >
                {copy.refresh}
              </Button>
              {data && data.unreadCount > 0 && (
                <Button
                  variant="secondary"
                  disabled={loading || busyAction !== null}
                  onClick={() => void handleMarkRead({ all: true })}
                >
                  {copy.markAllRead}
                </Button>
              )}
            </>
          )}
        </div>
      </header>

      {!activeId && <p className={styles.empty}>{copy.emptyDirectory}</p>}

      {error && <Notice error>{error}</Notice>}

      {data && (
        <div className={styles.counts}>
          <span>
            {copy.total}: {data.total}
          </span>
          <span>
            {copy.unread}: {data.unreadCount}
          </span>
          <span>
            {copy.pending}: {data.pendingCount}
          </span>
          {data.abandonedCount > 0 && (
            <span>
              {copy.abandoned}: {data.abandonedCount}
            </span>
          )}
        </div>
      )}

      {data?.status === "blocked" && (
        <div className={styles.blockedBox}>
          <Notice error>
            {copy.blockedTitle}: {data.blocked?.reason ?? ""}
          </Notice>
          {data.blocked?.canResume === false && (
            <p className={styles.errorText}>{copy.resumeBlockedHint}</p>
          )}
          <div className={styles.blockedActions}>
            {data.blocked?.canResume !== false && (
              <Button
                variant="primary"
                disabled={busyAction !== null}
                onClick={() => void handleResume()}
              >
                {busyAction === "resume" ? copy.resuming : copy.resumeButton}
              </Button>
            )}
            <Button
              variant="secondary"
              disabled={busyAction !== null}
              onClick={() => void handleAbandon()}
            >
              {busyAction === "abandon" ? copy.dismissing : copy.dismissButton}
            </Button>
          </div>
        </div>
      )}

      {activeId && loading && !data && (
        <p className={styles.empty}>{copy.loading}</p>
      )}

      {data && data.letters.length === 0 && (
        <p className={styles.empty}>{copy.emptyLetters}</p>
      )}

      {data && data.letters.length > 0 && (
        <ul className={styles.list}>
          {data.letters.map((letter) => (
            <li
              key={letter.id}
              className={[
                styles.item,
                letter.unread ? styles.itemUnread : "",
                letter.deliveryState === "abandoned" ? styles.itemAbandoned : "",
              ]
                .filter(Boolean)
                .join(" ")}
            >
              <div className={styles.meta}>
                <div className={styles.metaLeft}>
                  <span className={styles.sender}>{letter.sender.name}</span>
                  <Badge>{copy.delivery[letter.deliveryState]}</Badge>
                  <Badge>
                    {letter.unread ? copy.unreadLabel : copy.readLabel}
                  </Badge>
                  <span>
                    {copy.sourcePrefix}: {letter.source}
                  </span>
                  <span>{formatTime(letter.receivedAt)}</span>
                </div>
                {letter.unread && (
                  <Button
                    variant="ghost"
                    disabled={busyAction !== null}
                    onClick={() => void handleMarkRead({ ids: [letter.id] })}
                  >
                    {copy.markRead}
                  </Button>
                )}
              </div>
              <p className={styles.text}>{letter.text}</p>
              {letter.responseText && (
                <p className={styles.reply}>
                  <strong>{copy.responseLabel}:</strong> {letter.responseText}
                </p>
              )}
              {letter.error && <p className={styles.errorText}>{letter.error}</p>}
            </li>
          ))}
        </ul>
      )}

      {data?.more && lastLetter && (
        <div className={styles.pager}>
          <Button
            variant="secondary"
            disabled={loading}
            onClick={() => void load(lastLetter.id)}
          >
            {copy.loadMore}
          </Button>
        </div>
      )}
    </section>
  );
}
