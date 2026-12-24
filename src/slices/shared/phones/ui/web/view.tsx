import {
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { ArrowLeft, Plus, X } from "lucide-react";
import { Button, Notice } from "#controls";
import { useCopy } from "#locale";
import type { Feature } from "@contract";
import { registered, open, stop, problem, type Opened, type Problem, type Registered } from "./client";
import { AddPhone } from "./AddPhone";
import { PhoneScreen } from "./PhoneScreen";
import { Shelf } from "./Phones";
import { useShelf } from "./book";
import { copy } from "./copy";
import s from "./phones.module.css";

/** Count registered phones only. Discovery can also include devices that have not been added. */
export function useOnlinePhones(active: boolean) {
  const [count, setCount] = useState(0);
  useEffect(() => {
    if (!active) return;
    const controller = new AbortController();
    let reading = false;
    const update = async () => {
      if (document.hidden || reading) return;
      reading = true;
      try {
        const { phones } = await registered(controller.signal);
        if (!controller.signal.aborted) setCount(phones.filter((phone) => phone.online).length);
      } catch {
        // Keep the previous successful count across transient failures.
      } finally {
        reading = false;
      }
    };
    void update();
    const timer = window.setInterval(update, 5000);
    document.addEventListener("visibilitychange", update);
    return () => {
      controller.abort();
      clearInterval(timer);
      document.removeEventListener("visibilitychange", update);
    };
  }, [active]);
  return count;
}

export type PhoneProps = Partial<Feature> & { paused?: boolean; onBack?: () => void; draft?: string };

// Adapted from Hornhoof V1 ui/Phones.tsx. The epoch prevents an older approval from reviving a phone after it was
// closed or the screen changed.
function useScreen(paused: boolean, draft: string | undefined, onChange: () => void) {
  const [selected, setSelected] = useState<Opened & { name: string }>();
  const [opening, setOpening] = useState("");
  const [failure, setFailure] = useState<Problem>();
  const epoch = useRef(0);
  const request = useRef<AbortController | null>(null);
  const session = useRef("");
  const previousDraft = useRef(draft);
  const close = useCallback(() => {
    epoch.current++;
    request.current?.abort();
    request.current = null;
    if (session.current) void stop(session.current);
    session.current = "";
  }, []);
  const end = useCallback(
    (error?: Problem) => {
      close();
      setSelected(undefined);
      setOpening("");
      setFailure(error);
      onChange();
    },
    [close, onChange],
  );

  useEffect(() => {
    if (paused || previousDraft.current !== draft) end();
    previousDraft.current = draft;
    const hide = () => {
      if (document.hidden) end();
    };
    const reset = () => end();
    document.addEventListener("visibilitychange", hide);
    window.addEventListener("pagehide", reset);
    return () => {
      document.removeEventListener("visibilitychange", hide);
      window.removeEventListener("pagehide", reset);
      close();
    };
  }, [paused, close, end, draft]);

  async function choose(phone: Registered) {
    const device = phone.screen;
    if (paused || opening || !device || document.hidden) return;
    close();
    const version = epoch.current;
    const ctrl = new AbortController();
    request.current = ctrl;
    setOpening(phone.id);
    setFailure(undefined);
    try {
      const linked = await open(device, !!draft?.trim(), ctrl.signal);
      if (version !== epoch.current || linked.device.id !== device || document.hidden) {
        void stop(linked.session);
        if (version === epoch.current) end("changed");
        return;
      }
      session.current = linked.session;
      setSelected({ ...linked, name: phone.name });
    } catch (error) {
      if (version === epoch.current) end(problem(error));
    } finally {
      if (version === epoch.current) setOpening("");
    }
  }
  return { selected, opening, failure, choose, end };
}

/** The screen of the phones: a card for each phone, the window of adding one, the screen of the one opened. */
export default function Phones({ paused = false, onBack, draft }: PhoneProps) {
  const t = useCopy(copy);
  const shelf = useShelf(paused);
  const { selected, opening, failure, choose, end } = useScreen(paused, draft, shelf.reread);
  const [adding, setAdding] = useState(false);
  const { reread } = shelf;
  const added = useCallback(() => {
    setAdding(false);
    reread();
  }, [reread]);
  useEffect(() => {
    if (paused) setAdding(false);
  }, [paused]);

  return (
    <section className={s.phones} aria-label={t.title}>
      <div className={s.head}>
        {onBack && (
          <Button
            variant="ghost"
            aria-label={t.backTo}
            title={t.backTo}
            onClick={() => {
              end();
              onBack();
            }}
          >
            <ArrowLeft />
          </Button>
        )}
        <h3>{selected?.name ?? t.title}</h3>
        {selected ? (
          <Button onClick={() => end()}>
            <X />
            {t.close}
          </Button>
        ) : (
          <Button
            variant={adding ? "secondary" : "primary"}
            aria-expanded={adding}
            disabled={paused}
            onClick={() => setAdding((open) => !open)}
          >
            <Plus />
            <span>{t.addPhoneAction}</span>
          </Button>
        )}
      </div>
      {paused ? (
        <Notice>{t.paused}</Notice>
      ) : selected ? (
        <PhoneScreen key={selected.session} phone={selected} onEnd={end} draft={draft?.trim() ? draft : undefined} />
      ) : (
        <>
          <Notice error>{failure && t[failure]}</Notice>
          {adding && <AddPhone onDone={added} />}
          {!shelf.read && <Notice>{t.waiting}</Notice>}
          <Shelf
            {...shelf}
            off={paused}
            opening={opening}
            onOpen={(phone) => void choose(phone)}
            onPair={() => setAdding(true)}
          />
        </>
      )}
    </section>
  );
}
