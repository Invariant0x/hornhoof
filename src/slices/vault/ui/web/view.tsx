import { useEffect, useId, useRef, useState } from "react";
import {
  ArrowLeft,
  Ban,
  CirclePlus,
  Copy,
  KeyRound,
  Landmark,
  LockKeyhole,
  ShieldCheck,
  Trash2,
  Waypoints,
} from "lucide-react";
import type { Feature } from "@contract";
import { Button, Field, Notice } from "#controls";
import { useLocale } from "#locale";
import { useVaultText } from "./copy";
import { kinds, type Visible, type Input, type Card, type Kind, type CopyField } from "./vault";
import { useVault, type Message } from "./useVault";
import s from "./vault.module.css";

type Props = Partial<Feature> & {
  hosted?: boolean;
  accountId?: string;
  initialProvider?: string;
  paused?: boolean;
  onChange?: (cards: readonly Visible[]) => void;
};
type Session = ReturnType<typeof useVault>;
type Decision = "delete" | "revoke" | "copy";
type Panel = { mode: "list" | "add" } | { mode: Decision; id: string };
const marks = { wallet: Landmark, exchange: Landmark, api: Waypoints };
const success = new Set<Message>(["copied", "locked", "added", "deleted", "revoked"]);

function Dial() {
  const id = useId();
  return (
    <div className={s.art} aria-hidden="true">
      <svg viewBox="0 0 360 340" fill="none">
        <defs>
          <radialGradient id={id}>
            <stop stopColor="#254e65" />
            <stop offset=".85" stopColor="#0e2234" />
            <stop offset="1" stopColor="#091626" />
          </radialGradient>
        </defs>
        <g transform="translate(180 170)" stroke="currentColor">
          {[152, 137, 110, 96, 72].map((r, i) => (
            <circle
              key={r}
              r={r}
              opacity={0.23 + i * 0.08}
              strokeDasharray={i === 1 ? "1 7" : i === 3 ? "3 4" : undefined}
            />
          ))}
          {Array.from({ length: 12 }, (_, i) => (
            <g key={i} transform={`rotate(${i * 30})`}>
              <path d="M-19 -130 H19 L27 -122 H-27Z" fill="#233d52" stroke="#4b728a" strokeWidth=".8" />
              <path d="M0 -155v12 M0 -103v13" opacity=".66" />
              <path
                d="M-30 -81 L-21 -89 H21 L30 -81 V-71 L17 -62 H-17 L-30 -71Z"
                fill="#102536"
                stroke="#34536a"
              />
              <circle r="2.2" cy="-125" fill="#93e5ff" stroke="none" />
            </g>
          ))}
          <path d="M-148 0h-30M148 0h30M0 -147v-21M0 147v21" opacity=".8" />
          <circle
            r="115"
            strokeDasharray="112 68.6"
            strokeDashoffset="32"
            strokeWidth="2"
            stroke="#8ee5ff"
          />
          <circle r="67" fill={`url(#${id})`} stroke="#7fbbd8" />
          <circle r="60" stroke="#477890" />
          <path d="M-28 -43L0 -53L28 -43" strokeWidth="2" />
        </g>
      </svg>
      <LockKeyhole className={s.center} aria-hidden="true" />
    </div>
  );
}

function Brand({ kind }: { kind: Kind }) {
  const Icon = marks[kind];
  return (
    <span className={s.brand} aria-hidden>
      <Icon />
    </span>
  );
}

function Status({ message }: { message?: Message }) {
  const text = useVaultText();
  if (!message) return null;
  return <Notice error={!success.has(message)}>{text[message]}</Notice>;
}

// Uncontrolled fields have no form names: there is nothing for a native
// browser form submission to send. No credential goes into React state.
function input(form: HTMLFormElement, field: string) {
  return form.querySelector<HTMLInputElement>('[data-field="' + field + '"]')!;
}
const privateInput = {
  autoComplete: "off",
  autoCapitalize: "none",
  autoCorrect: "off",
  spellCheck: false,
  required: true,
};
const passwordInput = { ...privateInput, autoComplete: "new-password", type: "password" };
function Gate({ vault, paused, hosted }: { vault: Session; paused?: boolean; hosted?: boolean }) {
  const text = useVaultText();
  const create = vault.gate === "create";
  const blocked = vault.pending || !!paused;
  return (
    <div className={s.gate}>
      <div className={s.illustration}>
        <Dial />
        <span>
          <ShieldCheck /> AES-256-GCM <i /> PBKDF2
        </span>
      </div>
      {vault.gate === "loading" ? (
        <p role="status">{text.checking}</p>
      ) : vault.gate === "unavailable" ? (
        <div className={s.entry}>
          <Status message={vault.message} />
          <Button onClick={() => vault.lock()}>{text.retry}</Button>
        </div>
      ) : (
        <form
          ref={vault.form}
          className={s.entry}
          autoComplete="off"
          onSubmit={(event) => {
            event.preventDefault();
            event.stopPropagation();
            if (blocked) return;
            const form = event.currentTarget;
            const pass = input(form, "master");
            const password = pass.value;
            if (create && password.trim().length < 12) {
              vault.tell("weak");
              pass.focus();
              return;
            }
            if (create && input(form, "again").value !== password) {
              vault.tell("mismatch");
              input(form, "again").focus();
              return;
            }
            form.reset();
            void vault.enter(password);
          }}
        >
          <h3>{create ? text.newVault : text.openVault}</h3>
          <p>{hosted ? text.separate : text.offlineSeparate}</p>
          <Field
            {...passwordInput}
            label={text.vaultPassword}
            data-field="master"
            maxLength={256}
            placeholder={create ? text.minimum : undefined}
            disabled={blocked}
          />
          {create && (
            <Field
              {...passwordInput}
              label={text.again}
              data-field="again"
              maxLength={256}
              disabled={blocked}
            />
          )}
          <Status message={vault.message} />
          <Button variant="primary" type="submit" className={s.primary} disabled={blocked}>
            <LockKeyhole />
            {vault.pending ? text.saving : create ? text.newVault : text.unlock}
          </Button>
          <small>{hosted ? text.hostedHint : text.localHint}</small>
        </form>
      )}
    </div>
  );
}

function EntryForm({
  initialProvider,
  vault,
  pending,
  done,
}: {
  initialProvider?: string;
  vault: Session;
  pending: boolean;
  done: () => void;
}) {
  const text = useVaultText();
  const [kind, choose] = useState<(typeof kinds)[number]>("exchange");
  return (
    <form
      className={s.setup}
      autoComplete="off"
      onSubmit={async (event) => {
        event.preventDefault();
        event.stopPropagation();
        if (pending) return;
        const form = event.currentTarget;
        const label = input(form, "label").value.trim();
        const entry: Input =
          kind === "exchange"
            ? {
                type: kind,
                label,
                login: input(form, "login").value,
                password: input(form, "password").value,
              }
            : {
                type: kind,
                label,
                key: input(form, "key").value,
                readOnly: input(form, "readOnly").checked,
              };
        form.reset();
        input(form, "label").value = label;
        if (await vault.change({ type: "add", entry })) done();
      }}
    >
      <header>
        <Button
          variant="ghost"
          aria-label={text.back}
          className={s.back}
          onClick={() => {
            vault.tell(undefined);
            done();
          }}
          disabled={pending}
        >
          <ArrowLeft />
        </Button>
        <h3>{text.newEntry}</h3>
      </header>
      <div className={s.services} role="group" aria-label={text.type}>
        {kinds.map((k) => (
          <Button
            key={k}
            aria-pressed={k === kind}
            disabled={pending}
            onClick={() => {
              choose(k);
              vault.tell(undefined);
            }}
          >
            <Brand kind={k} />
            {text[k]}
          </Button>
        ))}
      </div>
      <Field
        {...privateInput}
        label={text.service}
        data-field="label"
        maxLength={64}
        defaultValue={initialProvider}
        disabled={pending}
        hint={text.nameHint}
      />
      <div className={s.inputs} key={kind} data-kind={kind}>
        {kind === "exchange" ? (
          <>
            <Field
              {...privateInput}
              label={text.login}
              data-field="login"
              disabled={pending}
              maxLength={320}
            />
            <Field
              {...passwordInput}
              label={text.password}
              data-field="password"
              disabled={pending}
              maxLength={4096}
            />
          </>
        ) : (
          <>
            <Field
              {...passwordInput}
              label={text.key}
              data-field="key"
              disabled={pending}
              maxLength={8192}
            />
            <label className={s.consent}>
              <input type="checkbox" required disabled={pending} data-field="readOnly" />
              {text.confirmKey}
            </label>
          </>
        )}
      </div>
      <p className={s.help}>
        {kind === "api" ? text.keyHint : text.personalHint}
      </p>
      <Status message={vault.message} />
      <div className={s.actions}>
        <Button disabled={pending} onClick={done}>
          {text.cancel}
        </Button>
        <Button type="submit" variant="primary" disabled={pending} className={s.primary}>
          <ShieldCheck />
          {text.save}
        </Button>
      </div>
    </form>
  );
}

type RowProps = {
  card: Card;
  vault: Session;
  pending: boolean;
  mode?: Decision;
  choose: (decision?: Decision) => void;
};
function CopyPanel({ card, vault, pending, choose }: RowProps) {
  const text = useVaultText();
  const [field, setField] = useState<CopyField>(
    card.type === "exchange" ? "password" : card.type === "api" ? "key" : "address",
  );
  const auth = useRef<HTMLFormElement>(null);
  return (
    <div className={s.copyPanel}>
      {vault.ready ? (
        <>
          <strong>
            {card.label} · {text[field]}
          </strong>
          <p>{text.copyWarning}</p>
          <p>{text.copyExpiry}</p>
          <div className={s.actions}>
            <Button onClick={() => choose()}>{text.cancel}</Button>
            <Button
              variant="primary"
              className={s.primary}
              disabled={pending}
              onClick={() => void vault.copyOnce()}
            >
              <Copy />
              {text.copyNow}
            </Button>
          </div>
        </>
      ) : (
        <form
          autoComplete="off"
          ref={auth}
          onSubmit={(event) => {
            event.preventDefault();
            event.stopPropagation();
            if (pending) return;
            const form = event.currentTarget;
            const password = input(form, "check").value;
            form.reset();
            void vault.authorize(password, { id: card.id, field });
          }}
        >
          {card.type === "exchange" ? (
            <div role="group" className={s.fieldChoice} aria-label={text.copy}>
              {(["password", "login"] as const).map((id) => (
                <Button
                  key={id}
                  disabled={pending}
                  aria-pressed={field === id}
                  onClick={() => {
                    auth.current?.reset();
                    vault.tell(undefined);
                    setField(id);
                  }}
                >
                  {text[id]}
                </Button>
              ))}
            </div>
          ) : (
            <strong>{text[field]}</strong>
          )}
          <p>{text.copyHint}</p>
          <Field
            {...passwordInput}
            label={text.vaultPassword}
            data-field="check"
            disabled={pending}
            maxLength={256}
          />
          <Status message={vault.message} />
          <div className={s.actions}>
            <Button disabled={pending} onClick={() => choose()}>
              {text.cancel}
            </Button>
            <Button type="submit" className={s.primary} variant="primary" disabled={pending}>
              {text.check}
            </Button>
          </div>
        </form>
      )}
    </div>
  );
}
function EntryRow(props: RowProps) {
  const { card, vault, pending, mode, choose } = props;
  const text = useVaultText();
  const { language } = useLocale();
  const row = useRef<HTMLLIElement>(null);
  useEffect(() => {
    if (mode) row.current?.scrollIntoView({ block: "nearest" });
  }, [mode, vault.ready]);
  const action = (which: Decision, Icon: typeof Trash2) => (
    <Button
      aria-label={text[which] + " · " + card.label}
      title={text[which]}
      variant="ghost"
      disabled={pending || !!mode}
      onClick={() => choose(which)}
    >
      <Icon />
      <span>{text[which]}</span>
    </Button>
  );
  return (
    <li ref={row} data-inactive={card.revoked} data-confirm={!!mode}>
      <div className={s.row}>
        <div className={s.identity}>
          <Brand kind={card.type} />
          <strong>{card.label}</strong>
        </div>
        <div className={s.meta}>
          <span>{text[card.type === "wallet" ? "exchange" : card.type]}</span>
          <span className={s.permission}>
            {card.revoked
              ? text.inactive
              : card.type === "exchange"
                ? text.private
                : card.type === "api"
                  ? text.readonly
                  : text.public}
          </span>
          <time>
            {new Date(card.createdAt).toLocaleDateString(language, {
              day: "numeric",
              month: "short",
              year: "numeric",
            })}
          </time>
        </div>
        <div className={s.controls}>
          {!card.revoked && action("copy", Copy)}
          {!card.revoked && action("revoke", Ban)}
          {action("delete", Trash2)}
        </div>
      </div>
      {mode === "copy" ? (
        <CopyPanel {...props} />
      ) : mode ? (
        <div className={s.confirm} role="group">
          <div>
            <strong>{mode === "delete" ? text.deleteAsk : text.revokeAsk}</strong>
            <p>{mode === "delete" ? text.deleteHint : text.revokeHint}</p>
          </div>
          <div className={s.actions}>
            <Button onClick={() => choose()} disabled={pending}>
              {text.cancel}
            </Button>
            <Button
              className={s.danger}
              variant="danger"
              disabled={pending}
              onClick={async () => {
                if (!pending && (await vault.change({ type: mode, id: card.id }))) choose();
              }}
            >
              {text[mode]}
            </Button>
          </div>
        </div>
      ) : null}
    </li>
  );
}

function Entries({
  vault,
  initialProvider,
  paused,
}: {
  vault: Session;
  initialProvider?: string;
  paused?: boolean;
}) {
  const text = useVaultText();
  const [panel, setPanel] = useState<Panel>(() =>
    initialProvider && !vault.cards.some((c) => c.provider === initialProvider.toLowerCase())
      ? { mode: "add" }
      : { mode: "list" },
  );
  const pending = !!paused || vault.pending;
  const top = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (top.current) top.current.scrollTop = 0;
  }, [panel.mode === "add"]);
  function change(panel: Panel) {
    if (vault.pending) return;
    if (vault.ready) vault.cancelCopy();
    vault.tell(undefined);
    setPanel(panel);
  }
  return (
    <div
      className={s.content}
      ref={top}
      onKeyDown={(e) => {
        if (e.key === "Escape" && panel.mode !== "list") {
          e.preventDefault();
          e.stopPropagation();
          change({ mode: "list" });
        }
      }}
    >
      {panel.mode === "add" ? (
        <EntryForm
          vault={vault}
          initialProvider={initialProvider}
          pending={pending}
          done={() => setPanel({ mode: "list" })}
        />
      ) : (
        <>
          <div className={s.heading}>
            <h3>
              {text.records} <small>{vault.cards.filter((c) => !c.revoked).length}</small>
            </h3>
            <Button
              className={s.primary}
              variant="primary"
              onClick={() => change({ mode: "add" })}
              disabled={pending}
            >
              <CirclePlus />
              {text.add}
            </Button>
          </div>
          {panel.mode !== "copy" && <Status message={vault.message} />}
          {!vault.cards.length ? (
            <div className={s.empty}>
              <KeyRound />
              <h3>{text.empty}</h3>
              <p>{text.emptyHint}</p>
            </div>
          ) : (
            <>
              <div className={s.listHead} aria-hidden>
                <span>{text.name}</span>
                <span>{text.type}</span>
                <span>{text.access}</span>
                <span>{text.date}</span>
                <span />
              </div>
              <ul className={s.list} aria-label={text.records}>
                {vault.cards.map((card) => (
                  <EntryRow
                    key={card.id}
                    card={card}
                    vault={vault}
                    pending={pending}
                    mode={"id" in panel && panel.id === card.id ? panel.mode : undefined}
                    choose={(mode) =>
                      mode
                        ? change({ mode, id: card.id })
                        : panel.mode === "copy"
                          ? change({ mode: "list" })
                          : setPanel({ mode: "list" })
                    }
                  />
                ))}
              </ul>
              <p className={s.caption}>{text.caption}</p>
            </>
          )}
        </>
      )}
    </div>
  );
}

function Screen({ hosted, accountId, initialProvider, paused, onChange }: Props) {
  const vault = useVault({ hosted, accountId }, onChange);
  const text = useVaultText();
  const open = vault.gate === "open";
  return (
    <section
      className={s.root}
      aria-label={text.title}
      onPointerDown={vault.touch}
      onKeyDown={vault.touch}
    >
      <header className={s.toolbar}>
        <h2>
          <LockKeyhole aria-hidden />
          {text.title}
        </h2>
        <span className={s.stamp}>
          <ShieldCheck />
          {open
            ? text.encrypted
            : vault.gate === "create"
              ? hosted
                ? text.hosted
                : text.local
              : text.closed}
        </span>
        {open && (
          <>
            <span className={s.duration}>{hosted ? text.hosted : text.local}</span>
            <Button variant="ghost" className={s.lock} onClick={() => vault.lock()}>
              <LockKeyhole />
              {text.lock}
            </Button>
          </>
        )}
      </header>
      {paused && <p className={s.pause}>{text.pause}</p>}
      {open ? (
        <Entries vault={vault} initialProvider={initialProvider?.trim()} paused={paused} />
      ) : (
        <div className={s.content}>
          <Gate vault={vault} paused={paused} hosted={hosted} />
        </div>
      )}
    </section>
  );
}
export default function View(props: Props) {
  return <Screen key={JSON.stringify([!!props.hosted, props.accountId])} {...props} />;
}
