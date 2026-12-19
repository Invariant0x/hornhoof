import { useEffect, useRef, useState, type FormEvent } from "react";
import { ArrowLeft, Ban, Link2, RefreshCw, UserPlus } from "lucide-react";
import { api } from "#api";
import { Badge, Button, Field, Notice } from "#controls";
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
  const [confirm, ask] = useState(false);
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
        {confirm ? (
          <>
            <Button variant="ghost" disabled={disabled} onClick={() => ask(false)}>
              {t.cancel}
            </Button>
            <Button variant="danger" disabled={disabled} onClick={() => revoke(item)}>
              {t.revokeConfirm}
            </Button>
          </>
        ) : (
          <Button
            variant="ghost"
            disabled={disabled}
            onClick={() => ask(true)}
            aria-label={t.revokeTitle + " · " + item.email}
          >
            <Ban aria-hidden />
            {t.revoke}
          </Button>
        )}
      </div>
    </li>
  );
}

export function Invitations({ session, onBack, externalLink, publicUrl }: MembershipProps) {
  const t = useCopy(copy);
  const owner = session?.user?.owner === true;
  const members = session?.members.filter((member) => !member.owner) ?? [];
  const [existing, choose] = useState(false);
  const [list, show] = useState<Pending[]>([]);
  const [issued, issue] = useState<Issued>();
  const [error, fail] = useState<Problem>();
  const [busy, wait] = useState(true);
  const [revision, update] = useState(0);
  const active = useRef(false);
  const local = typeof window === "undefined" ? "" : window.location.origin;
  const address = origin(local, publicUrl ?? (session?.external ? local : undefined));

  useEffect(() => {
    if (!owner) return;
    const abort = new AbortController();
    wait(true);
    fail(undefined);
    api<Pending[]>(endpoint + "/invitations", { signal: abort.signal })
      .then((result) => {
        if (abort.signal.aborted) return;
        show(result);
        issue((last) => (result.some((item) => item.id === last?.invitation.id) ? last : undefined));
      })
      .catch((e) => {
        if (!abort.signal.aborted) fail(problem(e, "invite"));
      })
      .finally(() => {
        if (!abort.signal.aborted) wait(false);
      });
    return () => abort.abort();
  }, [owner, revision, address.value]);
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
    if (busy || active.current) return;
    active.current = true;
    wait(true);
    fail(undefined);
    try {
      await operation();
    } catch (e) {
      fail(problem(e, "invite"));
    } finally {
      active.current = false;
      wait(false);
    }
  }
  function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const email = String(new FormData(form).get("email")).trim();
    void run(async () => {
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
        {onBack && (
          <Button className={styles.back} variant="ghost" onClick={onBack}>
            <ArrowLeft aria-hidden />
            {t.back}
          </Button>
        )}
        {!owner ? (
          <Notice error>{t.ownerOnly}</Notice>
        ) : (
          <>
            <div className={styles.columns}>
              <div className={styles.box}>
                <h2>
                  <UserPlus aria-hidden />
                  {t.invitations}
                </h2>
                {members.length > 0 && (
                  <div className={styles.modes} role="group" aria-label={t.member}>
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
                  </div>
                )}
                <p>{existing ? t.loginHint : t.inviteHint}</p>
                <form method="post" onSubmit={create} className={styles.row}>
                  {existing ? (
                    <label className={styles.select}>
                      {t.member}
                      <select name="email" required disabled={busy} autoComplete="off">
                        {members.map((member) => (
                          <option value={member.email} key={member.id}>
                            {member.name} · {member.email}
                          </option>
                        ))}
                      </select>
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
                </form>
                {address.local ? (
                  <p className={styles.warning}>{t.local}</p>
                ) : (
                  <p>
                    {t.address} · <b>{address.value}</b>
                  </p>
                )}
                {issued && (
                  <div className={styles.result}>
                    <strong>{issued.login ? t.personal : t.invitation}</strong>
                    <CopyValue
                      key={issued.invitation.id}
                      value={invitation(address.value, issued.token, issued.login)}
                    />
                    <p>
                      {t.private} <b>{issued.invitation.email}</b>. {t.once}
                    </p>
                  </div>
                )}
                <Notice error>{error && t[error]}</Notice>
              </div>
              {externalLink && <div className={styles.external}>{externalLink}</div>}
            </div>
            <section className={styles.list} aria-label={t.pending} aria-busy={busy}>
              <div className={styles.heading}>
                <h3>{t.pending}</h3>
                <Badge>{list.length}</Badge>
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
