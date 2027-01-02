import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { ArrowRight, LogOut } from "lucide-react";
import { BrandMark, Button, CutFrame, Field, LanguageMenu, Notice, Loading } from "#controls";
import { useCopy } from "#locale";
import type { MembershipProps, Session } from "@contract";
import { mayLeave, post, problem, type Entry, type Problem } from "./access";
import { Invitations } from "./invitations";
import { copy } from "./copy";
import styles from "./membership.module.css";

function Gate({ children }: { children: ReactNode }) {
  return (
    <div className={styles.viewport}>
      <CutFrame as="div" className={styles.card}>
        <header className={styles.brand}>
          <BrandMark />
          <span>HORNHOOF</span>
          <LanguageMenu />
        </header>
        {children}
      </CutFrame>
    </div>
  );
}
type Ready = MembershipProps & { session: Session; onSession: (current: Session) => void };
function Login({ session, token, onSession }: Ready) {
  const t = useCopy(copy);
  const [step, setStep] = useState<Entry>(token ? "accept" : "login");
  const [busy, wait] = useState(false);
  const [error, fail] = useState<Problem>();
  const running = useRef(false);
  const creating = step === "accept";
  const blocked = session.setup && session.external;

  async function run(fn: () => Promise<void>) {
    if (running.current) return;
    running.current = true;
    wait(true);
    fail(undefined);
    try {
      await fn();
    } catch (e) {
      fail(problem(e, step));
    } finally {
      running.current = false;
      wait(false);
    }
  }
  // At this computer the owner's profile opens by itself, "Already a member?" included, unless they signed out here.
  const opening = !session.user && !creating && !session.external && !session.closed;
  function open() {
    void run(async () => onSession(await post<Session>("local")));
  }
  useEffect(() => {
    if (opening) open();
  }, [opening]);
  function logout() {
    void run(async () => {
      await post<void>("logout");
      onSession({ ...session, user: null, members: [], setup: false });
    });
  }
  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const data = new FormData(form);
    const email = String(data.get("email")).trim();
    void run(async () => {
      const password = String(data.get("password"));
      const result = await post<Session>(step, {
        email,
        password,
        ...(step === "accept" && { name: String(data.get("name")).trim(), token }),
      });
      form.reset();
      onSession(result);
    });
  }
  const issue = <Notice error>{error && t[error]}</Notice>;
  if (session.user)
    return (
      <Gate>
        <h1>{session.user.name}</h1>
        <p>{session.user.email}</p>
        {token && <p>{t.leaveToAccept}</p>}
        {issue}
        {mayLeave(session) && (
          <Button onClick={logout} disabled={busy}>
            <LogOut aria-hidden />
            {t.signOut}
          </Button>
        )}
      </Gate>
    );
  if (blocked)
    return (
      <Gate>
        <h1>{t.setupPending}</h1>
        <p>{t.localFirst}</p>
      </Gate>
    );
  if (opening)
    return <Gate><Loading text={t.loading} error={error && t[error]} onRetry={open} /></Gate>;
  return (
    <Gate>
      <div className={styles.intro}>
        <h1>{t[step]}</h1>
        {step === "accept" && <p>{t.acceptText}</p>}
      </div>
      <form method="post" key={step} onSubmit={submit} className={styles.form} aria-busy={busy}>
        {creating && (
          <Field
            label={t.name}
            name="name"
            required
            autoComplete="name"
            maxLength={64}
            placeholder={t.nameHint}
            disabled={busy}
          />
        )}
        <Field
          label={t.email}
          name="email"
          type="email"
          autoComplete="username"
          autoCapitalize="off"
          required
          maxLength={254}
          placeholder="name@example.com"
          disabled={busy}
        />
        <Field
          label={t.password}
          name="password"
          type="password"
          autoComplete={creating ? "new-password" : "current-password"}
          required
          minLength={creating ? 8 : undefined}
          maxLength={256}
          hint={creating ? t.passwordHint : undefined}
          disabled={busy}
        />
        {issue}
        <Button type="submit" variant="primary" disabled={busy}>
          {busy ? t.waiting : t[`${step}Action`]}
          <ArrowRight aria-hidden />
        </Button>
        {step === "accept" && (
          <Button
            variant="ghost"
            disabled={busy}
            onClick={() => {
              fail(undefined);
              setStep("login");
            }}
          >
            {t.already}
          </Button>
        )}
      </form>
    </Gate>
  );
}

export default function View({ session, ...props }: MembershipProps) {
  if (!session) return null;
  if (props.mode === "invite") return <Invitations {...props} session={session} />;
  return (
    <Login
      {...props}
      session={session}
      key={(props.token ? "join" : "login") + ":" + (session.user?.id ?? "")}
      onSession={(value) => props.onSession?.(value)}
    />
  );
}
