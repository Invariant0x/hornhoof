// The window of connecting a phone: a QR the phone scans and, beside it, the six digits it shows instead. Whichever
// the phone gets first, it is paired, added and the window closes.
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { renderSVG } from "uqr";
import { ApiError } from "#api";
import { Button, Field, Notice } from "#controls";
import { useCopy } from "#locale";
import { pair, problem, type Pairing, type Problem } from "./client";
import { copy } from "./copy";
import s from "./addPhone.module.css";

/** How often the computer is asked whether the phone that scanned the QR is there. */
const LOOK_MS = 2000;
/** How long the QR is given to be scanned before the person is told that no phone answers. */
const QR_WAIT_MS = 30_000;

function random() {
  const bytes = crypto.getRandomValues(new Uint8Array(8));
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** The QR of Android's "Pair device with QR code": the phone announces itself under this name, with this password. */
function useQr(active: boolean, onDone: () => void, failed: (why: Problem) => void, say: (why: Problem) => void) {
  const [secret] = useState(() => ({ service: "hornhoof-" + random(), code: random() }));
  const [off, setOff] = useState(false);
  const image = useMemo(() => {
    const svg = renderSVG(`WIFI:T:ADB;S:${secret.service};P:${secret.code};;`, { border: 3 });
    return "data:image/svg+xml," + encodeURIComponent(svg);
  }, [secret]);
  useEffect(() => {
    if (!active) return;
    let timer = 0;
    let gone = false;
    let said = false;
    const controller = new AbortController();
    const since = Date.now();
    const look = async () => {
      try {
        if (!document.hidden) {
          await pair(secret, controller.signal);
          if (!gone) onDone();
          return;
        }
      } catch (error) {
        if (gone || controller.signal.aborted) return;
        // No computer here would hear the phone: the window keeps to the digits.
        if (error instanceof ApiError && error.message === "no_qr") {
          if (!gone) setOff(true);
          return;
        }
        // Not scanned yet is not seen: that is told only after the wait, anything else at once.
        const why = problem(error);
        if (!gone && why !== "not_seen") failed(why);
        else if (!gone && !said && Date.now() - since >= QR_WAIT_MS) {
          said = true;
          say(why);
        }
      }
      if (!gone) timer = window.setTimeout(look, LOOK_MS);
    };
    // At once the first time, so that a QR that cannot work is gone before it is read.
    timer = window.setTimeout(look, 0);
    return () => {
      gone = true;
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [active, secret, onDone, failed, say]);
  return off ? undefined : image;
}

function useCode(onDone: () => void) {
  const [code, setCode] = useState("");
  const [address, setAddress] = useState("");
  const [waiting, setWaiting] = useState(false);
  const [issue, setIssue] = useState<Problem>();
  // What the person is asked for beside the code: the address under it, or, once paired, the address of the page.
  const [ask, setAsk] = useState<"pairing" | "connect">();
  const step = useRef(ask);
  step.current = ask;
  const failed = useCallback((why: Problem) => {
    if (why === "paired_unseen") {
      // Just paired, the field itself asks for the address; an address that brought no phone is said.
      setIssue(step.current === "connect" ? why : undefined);
      setAsk("connect");
      setAddress("");
    } else {
      if (why === "not_seen") setAsk((step) => step ?? "pairing");
      setIssue(why);
      if (why === "code") setCode("");
    }
  }, []);
  // What the QR says after its wait covers no reason already shown, and nothing once the phone is paired.
  const say = useCallback((why: Problem) => {
    if (step.current !== "connect") setIssue((old) => old ?? why);
  }, []);
  async function send(body: Pairing) {
    setWaiting(true);
    setIssue(undefined);
    try {
      await pair(body);
      onDone();
    } catch (error) {
      failed(problem(error));
    } finally {
      setWaiting(false);
    }
  }
  function typed(value: string) {
    const digits = value.replace(/\D/g, "").slice(0, 6);
    setCode(digits);
    // A new code comes with a new port: with an address written, the person mends it and presses the button.
    if (digits.length === 6 && digits !== code && !address.trim()) void send({ code: digits });
  }
  function submit() {
    if (waiting || !address.trim()) return;
    if (ask === "connect") void send({ address: address.trim() });
    else if (code.length === 6) void send({ code, address: address.trim() });
  }
  return { code, address, setAddress, waiting, issue, say, ask, typed, submit, failed };
}

export function AddPhone({ onDone }: { onDone: () => void }) {
  const t = useCopy(copy);
  const by = useCode(onDone);
  const image = useQr(by.ask !== "connect", onDone, by.failed, by.say);
  // A paired phone is asked only for its address: there is nothing left to scan.
  const qr = by.ask === "connect" ? undefined : image;
  return (
    <section className={s.addPanel} aria-label={t.addPhoneTitle} data-no-qr={!qr || undefined}>
      <h4>{t.addPhoneTitle}</h4>
      {qr && <img className={s.qr} src={qr} alt="QR" />}
      <ol className={s.steps}>
        <li>{t.stepBuild}</li>
        <li>{t.stepWireless}</li>
        {qr && <li>{t.stepScan}</li>}
      </ol>
      <form
        className={s.addForm}
        onSubmit={(e) => {
          e.preventDefault();
          by.submit();
        }}
      >
        {by.ask !== "connect" && (
          <Field
            className={s.code}
            label={t.codeLabel}
            inputMode="numeric"
            autoComplete="off"
            value={by.code}
            disabled={by.waiting}
            onChange={(e) => by.typed(e.target.value)}
          />
        )}
        {by.ask && (
          <>
            <Field
              label={by.ask === "connect" ? t.connectAddress : t.pairAddress}
              placeholder="192.168.1.5:37099"
              autoComplete="off"
              value={by.address}
              disabled={by.waiting}
              onChange={(e) => by.setAddress(e.target.value)}
            />
            <Button type="submit" variant="primary" disabled={by.waiting || !by.address.trim()}>
              {t.connect}
            </Button>
          </>
        )}
        {by.waiting && <Notice>{t.pairing}</Notice>}
        <Notice error>{by.issue && t[by.issue]}</Notice>
      </form>
    </section>
  );
}
