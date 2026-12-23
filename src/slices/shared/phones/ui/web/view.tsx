import {
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type Dispatch,
  type RefObject,
  type SetStateAction,
} from "react";
import { ArrowLeft, Plus, RefreshCw, Smartphone, Wifi, Usb, PlugZap } from "lucide-react";
import { Button, Notice } from "#controls";
import { useCopy } from "#locale";
import type { Feature } from "@contract";
import { registered, list, open, stop, problem, type Device, type Offered, type Opened, type Problem } from "./client";
import { AddPhone } from "./AddPhone";
import { PhoneScreen } from "./PhoneScreen";
import { Registry } from "./Phones";
import { Book, Project } from "./book";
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

/** How a listed phone is plugged in. */
function Transport({ wireless }: { wireless: boolean }) {
  const t = useCopy(copy);
  return (
    <small data-transport={wireless ? "wireless" : "usb"}>
      {wireless ? <Wifi /> : <Usb />}
      {wireless ? t.wireless : t.usb}
    </small>
  );
}

function LocalList({
  devices,
  connecting,
  onChoose,
}: {
  devices: Device[];
  connecting: string;
  onChoose: (device: Device) => void;
}) {
  const t = useCopy(copy);
  return (
    <>
      <div className={s.devices}>
        {devices.map((device, i) => (
          <article key={device.id} className={s.card} data-transport={device.wireless ? "wireless" : "usb"}>
            <div className={s.icon}>
              <Smartphone />
            </div>
            <div className={s.bio}>
              <strong>
                {device.model || "Android"}
                {devices.length > 1 && " · " + (i + 1)}
              </strong>
              <Transport wireless={device.wireless} />
              <p className={s.transportHint}>{device.wireless ? t.wirelessHint : t.usbHint}</p>
              <span data-ready={device.status === "device"}>{t[device.status]}</span>
            </div>
            {device.status === "device" && (
              <Button
                variant={device.wireless ? undefined : "primary"}
                disabled={!!connecting}
                onClick={() => onChoose(device)}
              >
                {device.id === connecting ? t.checking : device.wireless ? t.connectWireless : t.connectUsb}
              </Button>
            )}
          </article>
        ))}
      </div>
      {devices.length > 0 && devices.every((d) => d.wireless) && <Notice>{t.onlyWireless}</Notice>}
    </>
  );
}

function RemotePreview({ offered }: { offered: Offered[] }) {
  const t = useCopy(copy);
  return (
    <div className={s.devices}>
      {offered.map((offer) => (
        <article
          key={offer.ref}
          className={s.card}
          data-transport={offer.transport === "wifi" ? "wireless" : "usb"}
        >
          <div className={s.icon}>
            <Smartphone />
          </div>
          <div className={s.bio}>
            <strong>{offer.model || "Android"}</strong>
            <Transport wireless={offer.transport === "wifi"} />
            <p className={s.transportHint}>{t.detectedRemote}</p>
          </div>
        </article>
      ))}
    </div>
  );
}

function useDiscovery(
  paused: boolean,
  active: boolean,
  attempt: number,
  epoch: RefObject<number>,
  request: RefObject<AbortController | null>,
  setDevices: (devices: Device[] | undefined) => void,
  setFailure: Dispatch<SetStateAction<Problem | undefined>>,
) {
  useEffect(() => {
    if (paused || active) return;
    let retired = false;
    let timer = 0;
    let loading = false;
    let activeCtrl: AbortController | null = null;
    const load = async () => {
      if (document.hidden || loading || retired) return;
      loading = true;
      const version = ++epoch.current;
      const ctrl = new AbortController();
      activeCtrl = ctrl;
      request.current = ctrl;
      try {
        const result = await list(ctrl.signal);
        if (!retired && epoch.current === version) {
          setDevices(result.devices);
          setFailure((prev) =>
            prev === "unavailable" || prev === "timeout" || prev === "denied" || prev === "unverified"
              ? undefined
              : prev,
          );
        }
      } catch (error) {
        if (!retired && epoch.current === version) {
          setDevices([]);
          setFailure(problem(error));
        }
      } finally {
        loading = false;
        if (!retired && epoch.current === version) timer = window.setTimeout(load, 5000);
      }
    };
    const resume = () => {
      if (!document.hidden) {
        window.clearTimeout(timer);
        void load();
      }
    };
    void load();
    document.addEventListener("visibilitychange", resume);
    return () => {
      retired = true;
      window.clearTimeout(timer);
      activeCtrl?.abort();
      activeCtrl = null;
      document.removeEventListener("visibilitychange", resume);
    };
  }, [attempt, paused, active, epoch, request, setDevices, setFailure]);
}

// Adapted from Hornhoof V1 ui/Phones.tsx. The epoch prevents an older probe
// or approval from reviving a phone after Stop or a change of screen.
function Phones({ paused = false, onBack, draft }: PhoneProps) {
  const t = useCopy(copy);
  const [devices, setDevices] = useState<Device[]>();
  const book = useContext(Book);
  const { show, refresh } = book;
  useEffect(() => show(devices), [show, devices]);
  const [selected, setSelected] = useState<Opened>();
  const [connecting, setConnecting] = useState("");
  const [failure, setFailure] = useState<Problem>();
  const [adding, setAdding] = useState(false);
  const [attempt, reload] = useState(0);
  const epoch = useRef(0);
  const request = useRef<AbortController | null>(null);
  const session = useRef("");
  const draftMode = !!draft?.trim();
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
      setConnecting("");
      setFailure(error);
      setDevices(undefined);
      reload((n) => n + 1);
    },
    [close],
  );
  const refreshAll = useCallback(() => {
    end();
    refresh();
  }, [end, refresh]);

  useEffect(() => {
    if (paused) setAdding(false);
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

  useDiscovery(paused, !!selected || !!connecting, attempt, epoch, request, setDevices, setFailure);

  async function choose(device: Device) {
    if (paused || connecting || device.status !== "device" || document.hidden) return;
    close();
    setAdding(false);
    const version = epoch.current;
    const ctrl = new AbortController();
    request.current = ctrl;
    setConnecting(device.id);
    setFailure(undefined);
    try {
      const linked = await open(device.id, draftMode, ctrl.signal);
      if (version !== epoch.current || linked.device.id !== device.id || document.hidden) {
        void stop(linked.session);
        if (version === epoch.current) end("changed");
        return;
      }
      session.current = linked.session;
      setSelected(linked);
    } catch (error) {
      if (version === epoch.current) end(problem(error));
    } finally {
      if (version === epoch.current) setConnecting("");
    }
  }

  const inlineRefresh = adding && book.candidates.length === 0 && devices !== undefined;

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
        <h3>{selected?.device.model ?? t.title}</h3>
        {selected ? (
          <Button variant="danger" onClick={() => end()}>
            <PlugZap />
            {t.stop}
          </Button>
        ) : (
          <div className={s.headActions}>
            <Button
              variant={adding ? "secondary" : "primary"}
              aria-expanded={adding}
              disabled={paused || !!connecting}
              onClick={() => setAdding((openPanel) => !openPanel)}
            >
              <Plus />
              <span>{t.addPhoneAction}</span>
            </Button>
            {!inlineRefresh && (
              <Button
                title={t.reload}
                aria-label={t.reload}
                disabled={paused || !!connecting || !devices}
                onClick={refreshAll}
              >
                <RefreshCw />
                <span className={s.reloadLabel}>{t.reload}</span>
              </Button>
            )}
          </div>
        )}
      </div>
      {paused ? (
        <Notice>{t.paused}</Notice>
      ) : selected ? (
        <PhoneScreen key={selected.session} phone={selected} onEnd={end} draft={draftMode ? draft : undefined} />
      ) : (
        <>
          <Notice error>{failure && t[failure]}</Notice>
          {adding && (
            <AddPhone
              devices={devices}
              candidates={book.candidates}
              registeredCount={book.phones.length}
              busy={book.busy}
              off={book.off}
              notice={book.notice}
              onAdd={book.onAdd}
              onRefresh={refreshAll}
              onDone={() => setAdding(false)}
            />
          )}
          {!adding && !devices && !failure && <Notice>{t.waiting}</Notice>}
          {!adding && devices?.length === 0 && !failure && book.offered.length === 0 && (
            <div className={s.empty}>
              <Smartphone />
              <strong>{t.empty}</strong>
            </div>
          )}
          {devices && devices.length > 0 && (
            <LocalList devices={devices} connecting={connecting} onChoose={(d) => void choose(d)} />
          )}
          {!adding && book.offered.length > 0 && <RemotePreview offered={book.offered} />}
          {!adding && (
            <p className={s.hint}>{devices?.some((d) => d.status === "device") ? t.private : t.guide}</p>
          )}
        </>
      )}
    </section>
  );
}

/** The screen of the phones: the phones of this computer, and the registry of the project's phones below them. */
export default function Page(props: PhoneProps) {
  return (
    <Project paused={props.paused}>
      <Phones {...props} />
      <Registry paused={props.paused} />
    </Project>
  );
}
