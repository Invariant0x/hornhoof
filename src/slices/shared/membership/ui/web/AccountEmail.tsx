import { useState, type FormEvent } from "react";
import type { Session } from "@contract";
import { ApiError } from "#api";
import { Button, Field, Notice } from "#controls";
import { fillTemplate, useCopy, useLocale } from "#locale";
import { post, problem, type Problem } from "./access";
import { copy } from "./copy";
import styles from "./membership.module.css";

export function AccountEmail({ session }: { session: Session }) {
  const t = useCopy(copy);
  const { language } = useLocale();
  const [editing, edit] = useState(false);
  const [busy, wait] = useState(false);
  const [sent, confirm] = useState("");
  const [error, fail] = useState<Problem | "usedEmail">();
  if (!session.user) return null;

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const email = String(new FormData(event.currentTarget).get("email")).trim();
    wait(true);
    fail(undefined);
    try {
      await post("email", { email, language });
      confirm(email);
      edit(false);
    } catch (e) {
      fail(e instanceof ApiError && e.status === 409 ? "usedEmail" : problem(e, "login"));
    } finally {
      wait(false);
    }
  }

  return (
    <section className={styles.accountEmail} aria-label={t.email}>
      <div>
        <span>{t.email}<strong>{session.user.email}</strong></span>
        {!editing && session.mailReady && (
          <Button onClick={() => edit(true)}>{sent ? t.again : t.changeEmail}</Button>
        )}
      </div>
      {!session.mailReady && <small>{t.noMail}</small>}
      {editing && (
        <form method="post" onSubmit={submit} aria-busy={busy}>
          <Field label={t.newEmail} name="email" type="email" autoComplete="email" maxLength={254} required disabled={busy} />
          <Button variant="primary" type="submit" disabled={busy}>{busy ? t.waiting : t.loginAction}</Button>
          <Button variant="ghost" disabled={busy} onClick={() => { edit(false); fail(undefined); }}>{t.cancel}</Button>
        </form>
      )}
      {error && <Notice error>{t[error]}</Notice>}
      {sent && sent.toLowerCase() !== session.user.email && !editing && <small role="status">{fillTemplate(t.confirmEmail, { email: sent })}</small>}
    </section>
  );
}
