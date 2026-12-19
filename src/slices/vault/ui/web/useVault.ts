import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { InvalidEnvelope, Overflow, WrongPassword } from "./cipher";
import {
  Conflict,
  SessionChanged,
  Unavailable,
  repository,
  sameSnapshot,
  type Snapshot,
  type StorageScope,
} from "./storage";
import {
  Vault,
  copyWindow,
  directory,
  CopyUnavailable,
  Expired,
  InvalidInput,
  type Change,
  type RequestCopy,
  type Card,
  type Permit,
  type Visible,
} from "./vault";

type Gate = "loading" | "create" | "unlock" | "open" | "unavailable";
export type Message =
  | "copied"
  | "expired"
  | "locked"
  | "clipboardDenied"
  | "storageFull"
  | "accountChanged"
  | "unavailable"
  | "changed"
  | "corrupt"
  | "wrong"
  | "unsupported"
  | "failed"
  | "weak"
  | "mismatch"
  | "added"
  | "deleted"
  | "revoked"
  | "inputLabel"
  | "inputLogin"
  | "inputPassword"
  | "inputApiKey"
  | "inputReadOnly"
  | "duplicate"
  | "publicName";
const invalidFields = {
  label: "inputLabel",
  login: "inputLogin",
  password: "inputPassword",
  apiKey: "inputApiKey",
  readOnly: "inputReadOnly",
  duplicate: "duplicate",
  publicName: "publicName",
} as const;

function userError(e: unknown): Message {
  if (e instanceof Conflict) return "changed";
  if (e instanceof SessionChanged) return "accountChanged";
  if (e instanceof InvalidEnvelope) return "corrupt";
  if (e instanceof WrongPassword) return "wrong";
  if (e instanceof Overflow) return "storageFull";
  if (e instanceof Unavailable) return "unavailable";
  if (e instanceof Expired) return "expired";
  if (e instanceof CopyUnavailable) return "clipboardDenied";
  return "failed";
}
const idleMillis = 3 * 60_000;
export function useVault(
  { hosted, accountId }: StorageScope,
  onChange?: (cards: readonly Visible[]) => void,
) {
  const repo = useMemo(() => repository({ hosted, accountId }), [hosted, accountId]);
  const session = useRef<Vault>(undefined);
  const snapshot = useRef<Snapshot>(undefined);
  const access = useRef<AbortController>(undefined);
  const grant = useRef<Permit>(undefined);
  const expiry = useRef<number>(undefined);
  const idle = useRef<number>(undefined);
  const notify = useRef(onChange);
  const form = useRef<HTMLFormElement>(null);
  const [gate, setGate] = useState<Gate>("loading");
  const [pending, setPending] = useState(false);
  const [cards, setCards] = useState<readonly Card[]>([]);
  const [ready, setReady] = useState(false);
  const [message, tell] = useState<Message>();

  useEffect(() => {
    notify.current = onChange;
  }, [onChange]);

  const clearPermit = useCallback(() => {
    clearTimeout(expiry.current);
    grant.current?.dispose();
    grant.current = undefined;
  }, []);

  const discard = useCallback(() => {
    access.current?.abort();
    access.current = undefined;
    clearPermit();
    clearTimeout(idle.current);
    form.current?.reset();
    const open = session.current;
    session.current = undefined;
    snapshot.current = undefined;
    if (open?.cards.some((row) => !row.revoked)) notify.current?.([]);
  }, [clearPermit]);

  const lock = useCallback(
    (reason?: Message) => {
      discard();
      setPending(false);
      setReady(false);
      setCards([]);
      tell(reason);
      if (!globalThis.crypto?.subtle) {
        tell("unsupported");
        setGate("unavailable");
        return;
      }
      setGate("loading");
      const controller = new AbortController();
      access.current = controller;
      void repo
        .read(controller.signal)
        .then((value) => {
          if (controller.signal.aborted) return;
          snapshot.current = value;
          setGate(value.blob === null ? "create" : "unlock");
        })
        .catch((e) => {
          if (!controller.signal.aborted) {
            tell(userError(e));
            setGate("unavailable");
          }
        })
        .finally(() => {
          if (access.current === controller) access.current = undefined;
        });
    },
    [discard, repo],
  );

  const touch = useCallback(() => {
    if (!session.current) return;
    clearTimeout(idle.current);
    idle.current = window.setTimeout(() => lock("locked"), idleMillis);
  }, [lock]);

  useLayoutEffect(() => {
    lock();
    const hide = () => lock();
    const visibility = () => {
      if (document.hidden) hide();
    };
    const changed = (event: StorageEvent) => {
      if (!repo.hosted && (event.key === repo.key || event.key === null)) lock("changed");
    };
    window.addEventListener("storage", changed);
    document.addEventListener("visibilitychange", visibility);
    window.addEventListener("pagehide", hide);
    return () => {
      window.removeEventListener("storage", changed);
      document.removeEventListener("visibilitychange", visibility);
      window.removeEventListener("pagehide", hide);
      discard();
    };
  }, [lock, discard, repo]);

  function begin() {
    if (access.current || !snapshot.current) return;
    const controller = new AbortController();
    access.current = controller;
    setPending(true);
    tell(undefined);
    return controller.signal;
  }
  function finish(signal: AbortSignal) {
    if (access.current?.signal !== signal) return;
    access.current = undefined;
    setPending(false);
  }
  function install(next: Vault, saved: Snapshot) {
    const previous = session.current;
    session.current = next;
    snapshot.current = saved;
    setCards(next.cards);
    setGate("open");
    touch();
    const active = directory(next.cards);
    if (!previous || JSON.stringify(active) !== JSON.stringify(directory(previous.cards)))
      notify.current?.(active);
  }
  async function enter(password: string) {
    const signal = begin();
    if (!signal) return false;
    try {
      const previous = snapshot.current!;
      const next =
        previous.blob === null
          ? await Vault.create(password, repo.scope)
          : await Vault.open(password, previous.blob, repo.scope);
      signal.throwIfAborted();
      const saved =
        previous.blob === null
          ? await repo.commit(previous, next.blob, signal)
          : await repo.read(signal);
      signal.throwIfAborted();
      if (previous.blob !== null) sameSnapshot(previous, saved);
      install(next, saved);
      return true;
    } catch (e) {
      if (!signal.aborted) lock(userError(e));
      return false;
    } finally {
      finish(signal);
    }
  }
  async function change(event: Change) {
    const open = session.current;
    if (!open) return false;
    const signal = begin();
    if (!signal) return false;
    clearPermit();
    setReady(false);
    try {
      const previous = snapshot.current!;
      const next = await open.change(event);
      signal.throwIfAborted();
      const saved = await repo.commit(previous, next.blob, signal);
      signal.throwIfAborted();
      install(next, saved);
      tell(event.type === "add" ? "added" : event.type === "revoke" ? "revoked" : "deleted");
      return true;
    } catch (e) {
      if (!signal.aborted) {
        if (e instanceof InvalidInput) tell(invalidFields[e.issue]);
        else lock(userError(e));
      }
      return false;
    } finally {
      finish(signal);
    }
  }
  function cancelCopy() {
    clearPermit();
    setReady(false);
    tell(undefined);
  }
  async function authorize(password: string, request: RequestCopy) {
    const open = session.current;
    if (!open) return;
    const signal = begin();
    if (!signal) return;
    clearPermit();
    setReady(false);
    let permit: Permit | undefined;
    try {
      const previous = snapshot.current!;
      permit = await open.authorize(password, request);
      signal.throwIfAborted();
      sameSnapshot(previous, await repo.read(signal));
      signal.throwIfAborted();
      grant.current = permit;
      setReady(true);
      expiry.current = window.setTimeout(() => {
        clearPermit();
        setReady(false);
        tell("expired");
      }, copyWindow);
    } catch (e) {
      permit?.dispose();
      if (!signal.aborted) lock(userError(e));
    } finally {
      finish(signal);
    }
  }
  async function copyOnce() {
    const permit = grant.current;
    if (!permit) return;
    const signal = begin();
    if (!signal) return;
    grant.current = undefined;
    clearTimeout(expiry.current);
    setReady(false);
    try {
      // A remote revocation or session change can happen during the
      // confirmation window. Recheck the original revision before copying.
      const previous = snapshot.current!;
      sameSnapshot(previous, await repo.read(signal));
      signal.throwIfAborted();
      await permit.consume();
      if (!signal.aborted) lock("copied");
    } catch (e) {
      if (!signal.aborted) lock(userError(e));
    } finally {
      permit.dispose();
      finish(signal);
    }
  }
  return {
    gate,
    lock,
    touch,
    cards,
    pending,
    message,
    tell,
    form,
    enter,
    change,
    authorize,
    copyOnce,
    ready,
    cancelCopy,
  };
}
