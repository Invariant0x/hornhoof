import { useState, type FormEvent } from "react";
import type { Session } from "@contract";
import { ApiError } from "#api";
import { Button, Field, Notice } from "#controls";
import { useCopy } from "#locale";
import { problem, setPassword, updateProfile, type Problem } from "./access";
import { copy } from "./copy";
import styles from "./membership.module.css";

type Props = {
  session: Session;
  /** Makes the change and takes the session it answers with. */
  change: (make: () => Promise<Session>) => Promise<unknown>;
};

/** One's own way in: the address and the password, each changed where it stands. */
export function AccountEmail({ session, change }: Props) {
  const t = useCopy(copy);
  const [editing, edit] = useState<"email" | "password">();
  const [busy, wait] = useState(false);
  const [saved, save] = useState(false);
  const [error, fail] = useState<Problem | "usedEmail" | "wrongCurrent">();
  const user = session.user;
  if (!user) return null;
  const askCurrent = session.external && session.password;

  const open = (what?: "email" | "password") => {
    edit(what);
    fail(undefined);
    save(false);
  };
  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const data = new FormData(event.currentTarget);
    const value = (name: string) => String(data.get(name) ?? "");
    wait(true);
    fail(undefined);
    try {
      await change(() =>
        editing === "email"
          ? updateProfile({ name: user!.name, email: value("email").trim(), current: value("current") })
          : setPassword(value("password"), value("current")),
      );
      edit(undefined);
      save(editing === "password");
    } catch (e) {
      const status = e instanceof ApiError ? e.status : undefined;
      if (status === 403) fail("wrongCurrent");
      else if (editing === "email") fail(status === 409 ? "usedEmail" : problem(e, "login"));
      else fail(problem(e, "accept"));
    } finally {
      wait(false);
    }
  }

  return (
    <section className={styles.accountEmail} aria-label={t.account}>
      <div>
        <span>{t.email}<strong>{user.email}</strong></span>
        <Button disabled={busy} onClick={() => open("email")}>{t.changeEmail}</Button>
      </div>
      <div>
        <span>{t.password}<strong>{session.password ? "••••••••" : t.notSet}</strong></span>
        <Button disabled={busy} onClick={() => open("password")}>
          {session.password ? t.changePassword : t.setPassword}
        </Button>
      </div>
      {editing && (
        <form method="post" key={editing} onSubmit={submit} aria-busy={busy}>
          {editing === "email" ? (
            <Field label={t.newEmail} name="email" type="email" autoComplete="username" maxLength={254} required disabled={busy} />
          ) : (
            <input type="email" autoComplete="username" value={user.email} readOnly hidden />
          )}
          {askCurrent && (
            <Field label={t.currentPassword} name="current" type="password" autoComplete="current-password"
              maxLength={256} required disabled={busy} />
          )}
          {editing === "password" && (
            <Field label={t.newPassword} name="password" type="password" autoComplete="new-password"
              minLength={8} maxLength={256} required hint={t.passwordHint} disabled={busy} />
          )}
          <Button variant="primary" type="submit" disabled={busy}>{busy ? t.waiting : t.save}</Button>
          <Button variant="ghost" disabled={busy} onClick={() => open()}>{t.cancel}</Button>
        </form>
      )}
      {error && <Notice error>{t[error]}</Notice>}
      {saved && <small role="status">{t.passwordSaved}</small>}
    </section>
  );
}
