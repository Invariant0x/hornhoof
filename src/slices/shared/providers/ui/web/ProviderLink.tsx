import { useEffect, useRef, useState, type FormEvent } from "react";
import { ArrowRight, ExternalLink, KeyRound, Monitor } from "lucide-react";
import type { ProviderLinkProps } from "@contract";
import { Button, CopyButton, CutFrame, Field, Notice, Select, Loading } from "#controls";
import { ApiError, randomId } from "#api";
import { useCopy } from "#locale";
import {
  canCreateProfile,
  endpoint as localBase,
  isProviderEndpoint,
  matchesKind,
  pollDevice,
  problem,
  request,
  selectedProfile, signedInProfile,
  signIn,
  type Fetching,
  type Auth,
  type Catalog,
  type Kind,
  type Ticket,
} from "./client";
import {isClaudeUrl,isVerificationUrl,isGoogleUrl,isGrokUrl,isKimiUrl,signsByCode} from "./verification";
import {ModelSetup,modelValues,setupCopy,setupKind,setupError,type Typed} from "./model-setup";
import { words } from "./wording";
import s from "./providerLink.module.css";
import { downloading, downloadingLine } from "./downloading";

const kinds={Codex:"plan",ChatGPT:"plan",Claude:"claude",Kimi:"kimi",GLM:"glm",Antigravity:"antigravity",Grok:"grok",API:"custom_api","Local model":"local_model","OpenAI API":"api","Codex API":"codex_api"} as const satisfies Record<ProviderLinkProps["provider"],Kind>;

function profilesFor(catalog: Catalog | undefined, kind: Kind, profileId?: string) {
  const all = catalog?.profiles.filter((p) => matchesKind(kind, p.kind)) ?? [];
  return profileId ? all.filter((p) => p.id === profileId) : all;
}

function initialProfile(catalog: Catalog | undefined, kind: Kind, name: string, profileId?: string) {
  const options = profilesFor(catalog, kind, profileId);
  const current =
    options.find((p) => p.name === name && p.id === catalog?.active) ??
    options.find((p) => p.name === name) ??
    options.find((p) => p.id === catalog?.active) ??
    options[0];
  return { options, choice: current?.id ?? "" };
}

export function shouldAutoLogin(
  endpoint: string,
  catalog: Catalog | undefined,
  kind: Kind,
  name: string,
  first = false,
) {
  if (!canCreateProfile(endpoint, catalog)) return false;
  // The first run has nothing to choose between when at most one sign-in is there.
  const options = initialProfile(catalog, kind, name).options.length;
  return options <= Number(first) && !setupKind(kind) && !!name.trim();
}

type Page = Extract<Auth, { status: "waiting" }>;
type Pending = { page: Page; ticket: Ticket; name: string };

function validPage(page: Page, kind: Kind) {
  if ("method" in page) return (kind === "claude" && page.method === "claude" && isClaudeUrl(page.url))||
    (kind==="antigravity"&&page.method==="antigravity"&&isGoogleUrl(page.url));
  return (
    ((kind==="plan"&&isVerificationUrl(page.url))||(kind==="kimi"&&isKimiUrl(page.url))||(kind==="grok"&&isGrokUrl(page.url)))&&
    typeof page.code === "string" &&
    /^[A-Za-z0-9-]{4,16}$/.test(page.code)
  );
}

export default function ProviderLink(props: ProviderLinkProps) {
  const t = useCopy(words);
  // What was typed for one's own API at an http address: it opens the local model form, then is tested.
  const [typed, keep] = useState<Typed>();
  const base = props.endpoint === undefined ? localBase : props.endpoint;
  if (!isProviderEndpoint(base))
    return (
      <div className={s.link}>
        <Notice error>{t.denied}</Notice>
        <Button onClick={props.onCancel}>{t.back}</Button>
      </div>
    );
  return <LinkForm key={JSON.stringify([base, props.provider, props.name, props.profileId])} {...props} endpoint={base}
    typed={typed} onLocalModel={(values) => { keep(values); props.onLocalModel(); }} />;
}

export function LinkForm({
  provider,
  name,
  profileId: asked,
  onConnected,
  onCancel,
  embedded,
  endpoint,
  initialCatalog,
  typed,
  onLocalModel,
  computer,
}: Omit<ProviderLinkProps, "onLocalModel"> & { endpoint: string; initialCatalog?: Catalog; typed?: Typed; onLocalModel: (typed: Typed) => void }) {
  const profiles = endpoint + "/profiles";
  const t = useCopy(words);
  const kind = kinds[provider];
  // The provider id stays "Local model" (a key); only what is shown is translated.
  const shown = provider === "Local model" ? t.localModel : provider;
  const extra=useCopy(setupCopy);
  const label = computer ? t.profileOn.replace("{name}", computer) : t.profile;
  const device=signsByCode(kind);
  const [catalog, setCatalog] = useState<Catalog | undefined>(initialCatalog);
  const [gone, setGone] = useState(false);
  const profileId = gone ? undefined : asked;
  const [picked, select] = useState(() => initialProfile(initialCatalog, kind, name, profileId).choice);
  const [pending, show] = useState<Pending>();
  const [error, report] = useState("");
  const [deleting, confirmDelete] = useState(false);
  const [busy, wait] = useState(false);
  const [fetching, setFetching] = useState<Fetching>();
  const sentence = useCopy(downloading);
  const [reload, refresh] = useState(0);
  const formRef = useRef<HTMLFormElement>(null);
  const started = useRef(false);
  const action = useRef<AbortController | null>(null);
  const ticket = useRef<Ticket | undefined>(undefined);
  const delivered = useRef(false);
  const callback = useRef(onConnected);
  const options = profilesFor(catalog, kind, profileId);
  const page = pending?.page;
  const manual = page && "method" in page;
  const canCreate = !profileId && canCreateProfile(endpoint, catalog);
  // A profile whose sign-in is gone is not listed: signing in again goes by its id.
  const unlisted = !!profileId && !options.some((p) => p.id === profileId);
  const choice = picked || (unlisted ? profileId : "");
  const lost = (reason: unknown) =>
    unlisted && canCreateProfile(endpoint, catalog) && reason instanceof ApiError && reason.status === 404;
  const blocked = !!catalog && !canCreate && !choice;
  const modelForm = canCreate && !choice && setupKind(kind) ? kind : undefined;
  const description=kind==="glm"?extra.fixed:kind==="custom_api"?extra.custom:kind==="local_model"?extra.local
    :kind==="kimi"||kind==="antigravity"||kind==="grok"?extra[kind]:t[kind];
  const removable = !profileId && !!choice && choice !== "main";

  useEffect(() => {
    callback.current = onConnected;
  }, [onConnected]);
  useEffect(() => {
    const ac = new AbortController();
    request<Catalog>(profiles, undefined, ac.signal)
      .then((data) => {
        if (ac.signal.aborted) return;
        if (!Array.isArray(data?.profiles)) throw Error();
        setCatalog(data);
        select(typed ? "" : initialProfile(data, kind, name, profileId).choice);
      })
      .catch((reason) => {
        if (!ac.signal.aborted) report(problem(reason, t));
      });
    return () => ac.abort();
  }, [kind, reload, name, profileId, t, profiles]);

  // The parent already collected the connection name and a Connect click.
  // With no existing profile or API key to choose, go directly to sign-in.
  useEffect(() => {
    if (!catalog || started.current || !formRef.current) return;
    started.current = true;
    if (!canCreate) return;
    if (typed || shouldAutoLogin(endpoint, catalog, kind, name, embedded)) formRef.current.requestSubmit();
  }, [catalog, kind, name, canCreate, endpoint, embedded]);

  useEffect(() => {
    const release = () => {
      action.current?.abort();
      const current = ticket.current;
      ticket.current = undefined;
      if (!current) return;
      // Page reload does not guarantee React unmount. Only send this
      // form's ticket, never the approval link, key or confirmation code.
      void fetch(endpoint + "/cancel", {
        method: "POST",
        credentials: "same-origin",
        mode: "same-origin",
        redirect: "error",
        cache: "no-store",
        keepalive: true,
        headers: { "X-Hornhoof": "bridge", "Content-Type": "application/json" },
        body: JSON.stringify(current),
      }).catch(() => {});
    };
    // A reload ends the attempt: its ticket is in this page's memory only and is cancelled here.
    window.addEventListener("pagehide",release);
    return () => {
      window.removeEventListener("pagehide",release);
      release();
    };
  }, [endpoint]);

  async function complete(id: string, signal: AbortSignal, window?: number) {
    const next = await request<Catalog>(profiles, undefined, signal);
    if (signal.aborted || delivered.current) return;
    setCatalog(next);
    signedInProfile(endpoint, next, kind, id);
    select(id);
    ticket.current = undefined;
    show(undefined);
    delivered.current = true;
    try {
      await callback.current(id, window ? extra.window.replace("{n}", String(window)) : undefined);
    } catch {
      delivered.current = false;
      report(t.linkFailed);
    }
  }

  useEffect(() => {
    if (!pending || busy) return;
    const { page: previous, ticket: session } = pending;
    const ac = new AbortController();
    const stop = pollDevice<Auth>(
      endpoint,
      async (login) => {
        if (ac.signal.aborted || ticket.current !== session) return;
        if (login.status === "waiting") {
          if (
            !validPage(login, kind) ||
            login.url !== previous.url ||
            ("code" in login && (!("code" in previous) || login.code !== previous.code))
          )
            throw Error(t.changed);
          // The answer to the code was lost on the way: the server has it.
          if ("submitted" in login && login.submitted && "submitted" in previous && !previous.submitted)
            show({ ...pending, page: login });
          return;
        }
        if (login.status === "failed" && login.reason) throw Error(login.reason === "expired" ? t.codeExpired : t.codeRefused);
        if (login.status !== "connected") throw Error(t.failed);
        await complete(session.expectedProfile, ac.signal);
      },
      (reason) => {
        if (ac.signal.aborted || ticket.current !== session) return;
        ticket.current = undefined;
        show(undefined);
        report(device && reason instanceof ApiError && reason.status===403?extra.expired:problem(reason, t));
        void request(endpoint + "/cancel", session).catch(() => {});
      },
      session,
    );
    return () => {
      ac.abort();
      stop();
    };
  }, [pending, busy, kind, t]);

  async function run(operation: (signal: AbortSignal) => Promise<void>) {
    if (action.current || delivered.current) return;
    const ac = new AbortController();
    action.current = ac;
    report("");
    wait(true);
    try {
      await operation(ac.signal);
    } catch (error) {
      const ship = error instanceof ApiError && (error.status === 503 || error.code === "machine-update");
      if (!ac.signal.aborted) report(modelForm&&error instanceof ApiError&&!ship?setupError(error,extra,(formRef.current?.elements.namedItem("baseUrl") as HTMLInputElement|null)?.value):problem(error,t));
    } finally {
      if (!ac.signal.aborted) wait(false);
      action.current = null;
    }
  }

  async function confirm(form: HTMLFormElement, signal: AbortSignal) {
    if (!pending || !manual || page.submitted) return;
    const input = form.elements.namedItem("confirmation") as HTMLInputElement;
    const code = input.value.trim();
    input.value = "";
    if (!code || code.length > 2048 || /\s/.test(code)) throw Error(t.invalidCode);
    try {
      await request(endpoint + "/login/code", { ...pending.ticket, code }, signal);
      if (!signal.aborted) show({ ...pending, page: { ...page, submitted: true } });
    } catch (e) {
      if (e instanceof ApiError && e.status === 400) throw Error(t.invalidCode);
      throw e;
    }
  }

  function connect(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!catalog || busy) return;
    const form = event.currentTarget;
    if (pending) {
      void run((signal) => confirm(form, signal));
      return;
    }
    if (!choice && !canCreate) return;
    // The server takes http only from a local model: the same connection goes on as one.
    if (!choice && modelForm === "custom_api" && /^http:/i.test((form.elements.namedItem("baseUrl") as HTMLInputElement).value)) {
      onLocalModel(Object.fromEntries(new FormData(form)) as Typed);
      return;
    }
    const open = async (signal: AbortSignal, choice: string) => {
      let next: Catalog;
      if (choice) {
        // Another computer's selection is its owner's: the sign-in there names its profile itself.
        next =
          endpoint !== localBase
            ? { ...catalog, active: choice }
            : await request<Catalog>(profiles, { action: "select", id: choice }, signal);
      } else {
        const field = form.elements.namedItem("profile") as HTMLInputElement | null;
        const label = field ? field.value.trim() : (name.trim() || shown).slice(0, 40);
        if (!label) throw Error(t.invalid);
        const settings=modelForm?modelValues(form,modelForm):{};
        next=await request<Catalog>(profiles,{action:"add",kind,name:label,...settings},signal);
      }
      if (signal.aborted) return;
      const active = choice && unlisted ? { id: choice, name } : selectedProfile(next, kind, choice || undefined);
      // New subscription rows are private to the sign-in attempt. Only
      // publish the selection to the form once the server confirms it.
      if (choice || modelForm) {
        setCatalog(next);
        select(active.id);
      }
      if (modelForm) {
        await complete(active.id, signal, next.window);
        return;
      }
      const session = { expectedProfile: active.id, attempt: randomId() };
      ticket.current = session;
      try {
        const login = await signIn(endpoint, session, signal, setFetching);
        if (signal.aborted) return;
        if (login.status === "waiting") {
          if (!validPage(login, kind)) throw Error(t.failed);
          show({ page: login, ticket: session, name: active.name });
          return;
        }
        if (login.status !== "connected") throw Error(t.failed);
        await complete(active.id, signal);
      } catch (e) {
        if (!signal.aborted && ticket.current === session) {
          ticket.current = undefined;
          if (!lost(e)) void request(endpoint + "/cancel", session).catch(() => {});
        }
        throw e;
      }
    };
    // The profile was deleted since: the sign-in goes into a new one, and a model's settings are asked for anew.
    void run((signal) =>
      open(signal, choice).catch((reason) => {
        if (!lost(reason)) throw reason;
        if (setupKind(kind)) return setGone(true);
        return open(signal, "");
      }),
    );
  }

  // Leaving the form ends its attempt at the server, with or without a connection to wait for.
  function cancel() {
    action.current?.abort();
    onCancel();
  }

  function remove() {
    if (!removable) return;
    void run(async (signal) => {
      const next = await request<Catalog>(profiles, { action: "delete", id: choice }, signal);
      if (signal.aborted) return;
      setCatalog(next);
      select("");
      confirmDelete(false);
    });
  }
  return (
    <form
      id={modelForm?"model-setup":undefined}
      ref={formRef}
      onInput={()=>{if(error)report("")}}
      className={s.link}
      data-embedded={!!embedded}
      method="post"
      autoComplete="off"
      onSubmit={connect}
      aria-busy={busy}
      aria-label={shown}
    >
      {!embedded && (
        <header>
          <span>{setupKind(kind) ? <KeyRound aria-hidden /> : <Monitor aria-hidden />}</span>
          <div>
            <h2>{shown}</h2>
            {computer ? <small>{t.onComputer.replace("{name}", computer)}</small> : !manual && <small>{name}</small>}
          </div>
        </header>
      )}
      {page ? (
        <>
          <p>{manual ? (kind==="antigravity"?extra.ag:t.browser) : (kind==="kimi"?extra.device:kind==="grok"?extra.xai:t.device)}</p>
          {"code" in page && (
            <div className={s.code}>
              <code id="device-code" dir="ltr">{page.code}</code>
              <CopyButton id="copy-code" value={page.code} text={t.copy} done={t.copied} disabled={busy}
                onResult={(ok) => { if (!ok) report(t.manual); }} />
            </div>
          )}
          {(!manual || !page.submitted) && (
            <CutFrame
              as="a"
              className={s.open}
              id={manual?"login-terminal-link":"verification-site"}
              href={page.url}
              target="_blank"
              rel="noopener noreferrer"
              referrerPolicy="no-referrer"
            >
              {manual ? (
                <SignIn to={kind==="antigravity"?extra.signIn:t.signInClaude} name={pending.name} />
              ) : (
                <span>{t.open} · <bdi>{new URL(page.url).hostname}</bdi></span>
              )}
              <ExternalLink aria-hidden />
            </CutFrame>
          )}
          {manual && !page.submitted && (
            <Field
              type="password"
              name="confirmation"
              label={kind==="antigravity"?extra.code:t.code}
              autoComplete="off"
              autoCorrect="off"
              autoCapitalize="off"
              disabled={busy}
              maxLength={2048}
              required
              spellCheck={false}
            />
          )}
          <Notice>{manual && page.submitted ? t.verifying : t.wait}</Notice>
        </>
      ) : catalog ? blocked ? (
        <Notice>{t.machineUpdate}</Notice>
      ) : (
        <>
          {options.length > 0 && (
            <label className={s.pick}>
              {label}
              <Select
                aria-label={label}
                disabled={busy || deleting}
                value={choice}
                onChange={(next) => {
                  select(next);
                  report("");
                }}
                options={[
                  ...options.map((p) => ({ value: p.id, label: (p.id === "main" && (p.name === "Main profile" || p.name === "Основной") ? t.primary : p.name) + (p.id === catalog.active ? " · " + t.current : "") })),
                  ...(canCreate ? [{ value: "", label: t.create }] : []),
                ]}
              />
            </label>
          )}
          {canCreate && !choice && options.length === 0 && !!name.trim() ? (
            <input name="profile" type="hidden" value={name.trim().slice(0, 40)} />
          ) : (
            canCreate && !choice && (
              <Field
                name="profile"
                label={t.name}
                required
                autoComplete="off"
                defaultValue={typed?.profile ?? (name.trim() || shown).slice(0, 40)}
                maxLength={40}
                disabled={busy}
              />
            )
          )}
          {modelForm&&<ModelSetup kind={modelForm} busy={busy} typed={typed}/>}
          <p>{deleting ? t.remove : description}</p>
          {removable && !deleting && (
            <Button variant="ghost" className={s.remove} disabled={busy} onClick={() => confirmDelete(true)}>
              {t.release}
            </Button>
          )}
        </>
      ) : (
        <Loading text={t.loading} error={error} />
      )}
      {kind === "antigravity" && !deleting && (
        <p>
          {extra.agAccept} <a href="https://antigravity.google/terms" target="_blank" rel="noreferrer">{extra.agTerms}</a>.
        </p>
      )}
      <div id={modelForm?"model-result":undefined} className={s.result}>
        <Notice error={!!error}>{catalog && (error|| (fetching?downloadingLine(sentence.version,fetching.client,fetching.version):busy&&modelForm?extra.checking:""))}</Notice>
      </div>
      <footer>
        {deleting ? (
          <>
            <Button variant="ghost" disabled={busy} onClick={() => confirmDelete(false)}>
              {t.keep}
            </Button>
            <Button variant="danger" disabled={busy} onClick={remove}>
              {t.confirmRemove}
            </Button>
          </>
        ) : (
          <>
            <Button variant="ghost" id={page&&!manual?"device-cancel":undefined} disabled={busy&&!modelForm} onClick={cancel}>
              {page ? t.cancel : t.back}
            </Button>
            {catalog && !blocked && (canCreate || !!choice || !!page) && (!page || (manual && !page.submitted)) && (
              <Button id={modelForm?"model-submit":undefined} variant="primary" type="submit" disabled={busy}>
                {busy
                  ? (modelForm?extra.checking:t.connecting)
                  : modelForm?extra.submit:page
                    ? t.verify
                    : !choice
                      ? t.save
                      : choice === catalog.active
                        ? t.connect
                        : t.use}
                {!busy && <ArrowRight aria-hidden />}
              </Button>
            )}
            {!catalog && error && (
              <Button
                onClick={() => {
                  report("");
                  refresh((n) => n + 1);
                }}
              >
                {t.retry}
              </Button>
            )}
          </>
        )}
      </footer>
    </form>
  );
}

/** The words of the sign-in button. The connection's name is said only where the words do not already say it. */
function SignIn({ to, name }: { to: string; name: string }) {
  return <span>{to}{!to.includes(name) && <> · <bdi>{name}</bdi></>}</span>;
}
