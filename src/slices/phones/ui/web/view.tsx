import { useCallback, useEffect, useRef, useState } from "react";
import { ArrowLeft, RefreshCw, Smartphone, Wifi, Usb, PlugZap } from "lucide-react";
import { Button, Notice } from "#controls";
import { useCopy } from "#locale";
import type { Feature } from "@contract";
import { list, open, stop, problem, type Device, type Opened, type Problem } from "./client";
import { PhoneScreen } from "./PhoneScreen";
import { copy } from "./copy";
import s from "./phones.module.css";

export type PhoneProps = Partial<Feature> & { paused?: boolean; onBack?: () => void; draft?: string };

// Adapted from Hornhoof V1 ui/Phones.tsx. The epoch prevents an older probe
// or approval from reviving a phone after Stop or a change of screen.
export default function Phones({ paused = false, onBack, draft }: PhoneProps) {
  const t = useCopy(copy);
  const [devices, setDevices] = useState<Device[]>();
  const [selected, setSelected] = useState<Opened>();
  const [connecting, setConnecting] = useState("");
  const [failure, setFailure] = useState<Problem>();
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

  useEffect(() => {
    if (paused || selected || connecting) return;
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
  }, [attempt, paused, selected, connecting]);

  async function choose(device: Device) {
    if (paused || connecting || device.status !== "device" || document.hidden) return;
    close();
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
          <Button
            title={t.reload}
            aria-label={t.reload}
            disabled={paused || !!connecting || !devices}
            onClick={() => end()}
          >
            <RefreshCw />
            <span>{t.reload}</span>
          </Button>
        )}
      </div>
      {paused ? (
        <Notice>{t.paused}</Notice>
      ) : selected ? (
        <PhoneScreen
          key={selected.session}
          phone={selected}
          onEnd={end}
          draft={draftMode ? draft : undefined}
        />
      ) : (
        <>
          <Notice error>{failure && t[failure]}</Notice>
          {!devices && !failure && <Notice>{t.waiting}</Notice>}
          {devices?.length === 0 && !failure && (
            <div className={s.empty}>
              <Smartphone />
              <strong>{t.empty}</strong>
            </div>
          )}
          <div className={s.devices}>
            {devices?.map((device, i) => (
              <article
                key={device.id}
                className={s.card}
                data-transport={device.wireless ? "wireless" : "usb"}
              >
                <div className={s.icon}>
                  <Smartphone />
                </div>
                <div className={s.bio}>
                  <strong>
                    {device.model || "Android"}
                    {devices.length > 1 && " · " + (i + 1)}
                  </strong>
                  <small data-transport={device.wireless ? "wireless" : "usb"}>
                    {device.wireless ? (
                      <>
                        <Wifi />
                        {t.wireless}
                      </>
                    ) : (
                      <>
                        <Usb />
                        {t.usb}
                      </>
                    )}
                  </small>
                  <p className={s.transportHint}>{device.wireless ? t.wirelessHint : t.usbHint}</p>
                  <span data-ready={device.status === "device"}>{t[device.status]}</span>
                </div>
                {device.status === "device" && (
                  <Button
                    variant={device.wireless ? undefined : "primary"}
                    disabled={!!connecting}
                    onClick={() => void choose(device)}
                  >
                    {device.id === connecting
                      ? t.checking
                      : device.wireless
                        ? t.connectWireless
                        : t.connectUsb}
                  </Button>
                )}
              </article>
            ))}
          </div>
          {devices && devices.length > 0 && devices.every((d) => d.wireless) && (
            <Notice>{t.onlyWireless}</Notice>
          )}
          <p className={s.hint}>{devices?.some((d) => d.status === "device") ? t.private : t.guide}</p>
        </>
      )}
    </section>
  );
}
