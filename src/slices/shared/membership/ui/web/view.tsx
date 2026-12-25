import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { ArrowRight, LogOut } from "lucide-react";
import { ApiError } from "#api";
import { BrandMark, Button, CutFrame, Field, LanguageMenu, Notice, Loading } from "#controls";
import { useCopy, useLocale } from "#locale";
import type { MembershipProps, Session } from "@contract";
import { currentSession, entry, post, problem, type Entry, type Problem } from "./access";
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
  const { language } = useLocale();
  const [step, setStep] = useState<Entry>(() => entry(session, token));
  const [sent, confirm] = useState(false);
  const [busy, wait] = useState(false);
  const [error, fail] = useState<Problem>();
  const running = useRef(false);
  const creating = step !== "login";
  const blocked = session.setup && session.external;

  // When a mail client opens the link elsewhere, resume this tab at its own address.
  useEffect(() => {
    if (!sent) return;
    const check = () => {
      if (!document.hidden) void currentSession().then((next) => {
        if (next.user) onSession(next);
      }).catch(() => {});
    };
    window.addEventListener("focus", check);
    document.addEventListener("visibilitychange", check);
    return () => {
      window.removeEventListener("focus", check);
      document.removeEventListener("visibilitychange", check);
    };
  }, [sent, onSession]);

  async function run(fn: () => Promise<void>) {
    if (running.current) return;
    running.current = true;
    wait(true);
    fail(undefined);
    try {
      await fn();
    } catch (e) {
      if (step === "setup" && e instanceof ApiError && e.status === 409) setStep("login");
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
    if (blocked || sent) return;
    const form = event.currentTarget;
    const data = new FormData(form);
    const email = String(data.get("email")).trim();
    void run(async () => {
      if (step === "login") {
        await post("login", { email, language });
        confirm(true);
        return;
      }
      const result = await post<Session>(step, {
        email,
        name: String(data.get("name")).trim(),
        ...(step === "accept" && { token }),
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
        <Button onClick={logout} disabled={busy}>
          <LogOut aria-hidden />
          {t.signOut}
        </Button>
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
  if (!creating && !session.mailReady)
    return (
      <Gate>
        <h1>{t.externalTitle}</h1>
        <p>{t.externalHint}</p>
        {issue}
      </Gate>
    );
  if (sent)
    return (
      <Gate>
        <h1>{t.sent}</h1>
        <p role="status">{t.sentText}</p>
        <Button onClick={() => confirm(false)}>{t.again}</Button>
      </Gate>
    );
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
          autoComplete="email"
          autoCapitalize="off"
          required
          maxLength={254}
          placeholder="name@example.com"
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

export default function View(props: MembershipProps) {
  const t = useCopy(copy);
  const [local, setLocal] = useState<Session>();
  const [retry, attempt] = useState(0);
  const [error, fail] = useState<Problem>();
  useEffect(() => {
    if (props.session) return;
    const abort = new AbortController();
    fail(undefined);
    currentSession(abort.signal, !!props.token)
      .then((value) => {
        if (!abort.signal.aborted) setLocal(value);
      })
      .catch((e) => {
        if (!abort.signal.aborted) fail(problem(e));
      });
    return () => abort.abort();
  }, [props.session, retry]);
  const session = props.session ?? local;
  if (!session)
    return (
      <Gate>
        <Loading text={t.loading} error={error && t[error]} onRetry={() => attempt(retry + 1)} />
      </Gate>
    );
  if (props.mode === "invite") return <Invitations {...props} session={session} />;
  return (
    <Login
      {...props}
      key={(props.token ? "join" : "login") + ":" + (session.user?.id ?? "")}
      session={session}
      onSession={(value) => {
        setLocal(value);
        props.onSession?.(value);
      }}
    />
  );
}
