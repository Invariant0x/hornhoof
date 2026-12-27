import { useEffect, useRef, useState, type FormEvent } from "react";
import { Ban, Link2, RefreshCw, UserPlus } from "lucide-react";
import { api, pollVisible } from "#api";
import { Badge, Button, Card, ConfirmInline, Field, FieldRow, Notice, Select, Tabs } from "#controls";
import { useCopy, useLocale } from "#locale";
import type { MembershipProps } from "@contract";
import {
  endpoint,
  invitation,
  origin,
  post,
  problem,
  type Issued,
  type Pending,
  type Problem,
} from "./access";
import { copy } from "./copy";
import { CopyValue } from "./CopyValue";
import styles from "./membership.module.css";

function ActiveRow({
  item,
  disabled,
  revoke,
}: {
  item: Pending;
  disabled: boolean;
  revoke: (item: Pending) => void;
}) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const expiry = new Date(item.expiresAt * 1000);
  return (
    <li className={styles.item}>
      <div>
        <b>{item.email}</b>
        <time dateTime={expiry.toISOString()}>
          {item.login ? t.personal : t.invitation} · {t.until}{" "}
          {expiry.toLocaleString(language, {
            day: "numeric",
            month: "short",
            hour: "2-digit",
            minute: "2-digit",
          })}
        </time>
      </div>
      <div className={styles.actions}>
        <ConfirmInline confirm={t.revokeConfirm} busy={disabled} onConfirm={() => revoke(item)}>
          {(ask) => (
            <Button variant="ghost" disabled={disabled} onClick={ask} aria-label={t.revokeTitle + " · " + item.email}>
              <Ban aria-hidden />
              {t.revoke}
            </Button>
          )}
        </ConfirmInline>
      </div>
    </li>
  );
}

export function Invitations({ session, externalLink, publicUrl, ensureAddress }: MembershipProps) {
  const t = useCopy(copy);
  const owner = session?.user?.owner === true;
  const members = session?.members.filter((member) => !member.owner) ?? [];
  const [existing, choose] = useState(false);
  const [chosen, pick] = useState("");
  const picked = members.some((member) => member.email === chosen) ? chosen : (members[0]?.email ?? "");
  const [list, show] = useState<Pending[]>([]);
  const [issued, issue] = useState<Issued>();
  const [error, fail] = useState<Problem | "usedEmail">();
  const [busy, wait] = useState(true);
  const [revision, update] = useState(0);
  const turn = useRef(0); // grows as an operation starts and ends: odd while one runs
  const local = typeof window === "undefined" ? "" : window.location.origin;
  const address = origin(local, publicUrl ?? (session?.external ? local : undefined));

  // An issued link that no longer waits is used or revoked: it is shown no more.
  const take = (result: Pending[]) => {
    show(result);
    issue((last) => (result.some((item) => item.id === last?.invitation.id) ? last : undefined));
  };

  useEffect(() => {
    if (!owner) return;
    const abort = new AbortController();
    wait(true);
    fail(undefined);
    api<Pending[]>(endpoint + "/invitations", { signal: abort.signal })
      .then((result) => {
        if (!abort.signal.aborted) take(result);
      })
      .catch((e) => {
        if (!abort.signal.aborted) fail(problem(e, "invite"));
      })
      .finally(() => {
        if (!abort.signal.aborted) wait(false);
      });
    return () => abort.abort();
  }, [owner, revision, address.value]);
  const waiting = list.length > 0;
  useEffect(() => {
    // A link is used on another device: the list is asked again while any link waits.
    if (!waiting) return;
    return pollVisible(10_000, (signal) => {
      const sent = turn.current;
      return api<Pending[]>(endpoint + "/invitations", { signal }).then((result) => {
        // An answer that overlapped an operation may be older than what is shown: the next one is fresh.
        if (sent % 2 === 0 && sent === turn.current) take(result);
      }).catch(() => {});
    });
  }, [waiting]);
  useEffect(() => {
    if (!list.length) return;
    const first = Math.min(...list.map((item) => item.expiresAt)) * 1000;
    const timer = window.setTimeout(
      () => {
        show((current) => current.filter((item) => item.expiresAt * 1000 > Date.now()));
        issue((last) => (last && last.invitation.expiresAt * 1000 <= Date.now() ? undefined : last));
      },
      Math.max(0, Math.min(86_400_000, first - Date.now() + 50)),
    );
    return () => window.clearTimeout(timer);
  }, [list]);

  async function run(operation: () => Promise<void>) {
    if (busy || turn.current % 2) return;
    turn.current += 1;
    wait(true);
    fail(undefined);
    try {
      await operation();
    } catch (e) {
      fail(problem(e, "invite"));
      // An answer that was lost, or another window: the link that stands in the way is shown, so it can be revoked.
      await api<Pending[]>(endpoint + "/invitations").then(take, () => {});
    } finally {
      turn.current += 1;
      wait(false);
    }
  }
  function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const email = String(new FormData(form).get("email")).trim();
    if (email.toLowerCase() === session?.user?.email) return fail("usedEmail");
    void run(async () => {
      // With no address to be had the link still works on this computer, and the warning under it says so.
      await ensureAddress?.().catch(() => {});
      const result = await post<Issued>("invitations", { email });
      issue(result);
      show((current) => [result.invitation, ...current]);
      if (!existing) form.reset();
    });
  }
  function revoke(item: Pending) {
    void run(async () => {
      await post<void>("revoke", { id: item.id });
      issue((last) => (last?.invitation.id === item.id ? undefined : last));
      show((current) => current.filter((entry) => entry.id !== item.id));
    });
  }
  return (
    <section className={styles.invites} aria-label={t.invitations}>
      <div className={styles.content}>
        {!owner ? (
          <Notice error>{t.ownerOnly}</Notice>
        ) : (
          <>
            <div className={styles.columns}>
              <Card
                className={styles.box}
                icon={<UserPlus aria-hidden />}
                heading={t.invitations}
                action={members.length > 0 && (
                  <Tabs className={styles.modes} aria-label={t.member}>
                    {[false, true].map((repeat) => (
                      <button
                        key={String(repeat)}
                        type="button"
                        aria-pressed={existing === repeat}
                        disabled={busy}
                        onClick={() => {
                          choose(repeat);
                          fail(undefined);
                        }}
                      >
                        {repeat ? t.existing : t.newMember}
                      </button>
                    ))}
                  </Tabs>
                )}
              >
                <FieldRow as="form" method="post" onSubmit={create}>
                  {existing ? (
                    <label className={styles.select}>
                      {t.member}
                      <Select name="email" aria-label={t.member} disabled={busy} value={picked} onChange={pick}
                        options={members.map((member) => ({ value: member.email, label: `${member.name} · ${member.email}` }))} />
                    </label>
                  ) : (
                    <Field
                      label={t.memberEmail}
                      name="email"
                      type="email"
                      required
                      maxLength={254}
                      autoCapitalize="off"
                      autoComplete="off"
                      placeholder="name@example.com"
                      disabled={busy}
                    />
                  )}
                  <Button type="submit" variant="primary" disabled={busy}>
                    <Link2 aria-hidden />
                    {t.create}
                  </Button>
                </FieldRow>
                {address.local && (issued || !ensureAddress) && <p className={styles.warning}>{t.local}</p>}
                {issued && (
                  <div className={styles.result}>
                    <strong>{issued.invitation.login ? t.personal : t.invitation}</strong>
                    <CopyValue
                      key={issued.invitation.id}
                      value={invitation(address.value, issued.token, issued.invitation.login)}
                    />
                    <p>
                      {t.private} <b>{issued.invitation.email}</b>. {t.once}
                    </p>
                  </div>
                )}
                <Notice error>{error && t[error]}</Notice>
              </Card>
              {externalLink && <div className={styles.external}>{externalLink}</div>}
            </div>
            <section className={styles.list} aria-label={t.pending} aria-busy={busy}>
              <div className={styles.heading}>
                <h3>{t.pending}</h3>
                <Badge>{list.length}</Badge>
                <small>{members.length ? t.lifeBoth : t.life}</small>
                <Button
                  variant="ghost"
                  aria-label={t.refresh}
                  title={t.refresh}
                  onClick={() => update(revision + 1)}
                  disabled={busy}
                >
                  <RefreshCw aria-hidden />
                </Button>
              </div>
              {list.length ? (
                <ul>
                  {list.map((item) => (
                    <ActiveRow key={item.id} item={item} disabled={busy} revoke={revoke} />
                  ))}
                </ul>
              ) : (
                !error && <p>{busy ? t.fetching : t.empty}</p>
              )}
            </section>
          </>
        )}
      </div>
    </section>
  );
}
