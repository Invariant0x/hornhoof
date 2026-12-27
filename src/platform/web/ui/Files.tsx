import { Fragment, useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode, type SyntheticEvent } from "react";
import { Download, File, FileArchive, FileAudio, FileCode, FileImage, FileSpreadsheet, FileText, FileVideo, Pause, Play, X } from "lucide-react";
import { useCopy } from "#locale";
import { CutFrame } from "./controls";
import { Modal } from "./Modal";
import s from "./files.module.css";

export type ShownFile = Readonly<{ id: string; name: string; type: string; size: number }>;

export function kindOf(type: string): "image" | "video" | "audio" | "file" {
  if (/^image\/(jpeg|png|webp|gif)$/.test(type)) return "image";
  if (type.startsWith("video/")) return "video";
  if (type.startsWith("audio/")) return "audio";
  return "file";
}

export const byteSize = (b: number, kb: string, mb: string) =>
  b < 1024 * 1024 ? Math.max(1, Math.round(b / 1024)) + " " + kb : (b / 1024 / 1024).toFixed(1) + " " + mb;

const copy = {
  en: { open: (name: string) => "Open " + name, play: "Play", pause: "Pause", position: "Position", download: "Download", close: "Close", kb: "KB", mb: "MB" },
  ru: { open: (name: string) => "Открыть " + name, play: "Слушать", pause: "Пауза", position: "Позиция", download: "Скачать", close: "Закрыть", kb: "КБ", mb: "МБ" },
  "pt-BR": { open: (name: string) => "Abrir " + name, play: "Ouvir", pause: "Pausar", position: "Posição", download: "Baixar", close: "Fechar", kb: "KB", mb: "MB" },
};

const ICONS: readonly [RegExp, typeof File][] = [
  [/^image\//, FileImage],
  [/^video\//, FileVideo],
  [/^audio\//, FileAudio],
  [/zip|tar|rar|7z|gzip/, FileArchive],
  [/sheet|excel|csv/, FileSpreadsheet],
  [/json|xml|html|javascript|x-sh/, FileCode],
  [/^text\/|pdf|word|document/, FileText],
];

/** Only one sound or video plays at a time. */
let sounding: HTMLMediaElement | undefined;
export function alone(e: Pick<SyntheticEvent<HTMLMediaElement>, "currentTarget">) {
  if (sounding !== e.currentTarget) sounding?.pause();
  sounding = e.currentTarget;
}

const BARS = 40;
/** A larger sound is not decoded for its picture: its bars stay flat. */
const DECODED = 20 << 20;
type Shape = { seconds: number; bars: readonly number[] };
const shapes = new Map<string, Promise<Shape>>();

/** The length and the loudness along a recording, read from the file itself: a browser's recording often names
 * no length. */
async function shapeOf(href: string): Promise<Shape> {
  const data = await (await fetch(href)).arrayBuffer();
  const sound = await new OfflineAudioContext(1, 1, 8000).decodeAudioData(data);
  const wave = sound.getChannelData(0);
  const step = Math.max(1, Math.floor(wave.length / BARS));
  const peaks = Array.from({ length: BARS }, (_, bar) => {
    let peak = 0;
    for (let i = bar * step; i < Math.min(wave.length, (bar + 1) * step); i++) peak = Math.max(peak, Math.abs(wave[i]!));
    return peak;
  });
  const loudest = Math.max(...peaks) || 1;
  return { seconds: sound.duration, bars: peaks.map((peak) => peak / loudest) };
}

export const clock = (seconds: number) =>
  Math.floor(seconds / 60) + ":" + String(Math.floor(seconds % 60)).padStart(2, "0");

/** What is said in a recording, as `src` answers: asked once, and again only while the server is still hearing it,
 * a server that does not answer meanwhile included. Returns the way to stop. */
export function hear(src: string, show: (text: string) => void) {
  const gone = new AbortController();
  let again: ReturnType<typeof setTimeout> | undefined;
  let hearing = false;
  const ask = async () => {
    const res = await fetch(src, { signal: gone.signal }).catch(() => undefined);
    if (res && res.status < 500) {
      const got = (res.ok ? await res.json().catch(() => ({})) : {}) as { text?: string | null; hearing?: boolean };
      // Without words the recording stands as it is.
      hearing = !got.text && !!got.hearing;
      if (got.text && !gone.signal.aborted) show(got.text);
    }
    if (hearing && !gone.signal.aborted) again = setTimeout(() => void ask(), 3000);
  };
  void ask();
  return () => {
    gone.abort();
    clearTimeout(again);
  };
}

function Words({ src }: { src: string }) {
  const [text, show] = useState("");
  useEffect(() => hear(src, show), [src]);
  return text ? <p className={s.words}>{text}</p> : null;
}

function Sound({ file, href }: { file: ShownFile; href: string }) {
  const t = useCopy(copy);
  const audio = useRef<HTMLAudioElement>(null);
  const [shape, show] = useState<Shape>();
  const [known, know] = useState(0);
  const [at, move] = useState(0);
  const [playing, play] = useState(false);
  useEffect(() => {
    let gone = false;
    if (file.size <= DECODED && typeof OfflineAudioContext === "function") {
      const read = shapes.get(href) ?? shapeOf(href);
      shapes.set(href, read);
      read.then(
        (got) => void (gone || show(got)),
        () => void shapes.delete(href),
      );
    }
    const element = audio.current;
    // A removed element would go on playing.
    return () => {
      gone = true;
      element?.pause();
    };
  }, [href, file.size]);
  const seconds = shape?.seconds ?? known;
  const bars = shape?.bars ?? Array.from({ length: BARS }, () => 0);
  const seek = (to: number) => {
    const element = audio.current;
    if (!element || !seconds) return;
    element.currentTime = Math.min(seconds, Math.max(0, to));
    move(element.currentTime);
  };
  const press = (e: PointerEvent<HTMLDivElement>) => {
    if (e.type === "pointerdown") e.currentTarget.setPointerCapture(e.pointerId);
    else if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
    const box = e.currentTarget.getBoundingClientRect();
    seek(((e.clientX - box.left) / box.width) * seconds);
  };
  const key = (e: KeyboardEvent) => {
    const to = { ArrowLeft: at - 5, ArrowRight: at + 5, Home: 0, End: seconds }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    seek(to);
  };
  // The name of a recorded voice message says nothing, whatever container the browser used.
  const voice = /^voice-(\d{8}-\d{6}\.\w+|.*\.webm)$/.test(file.name);
  return (
    <div className={s.sound} role="group" aria-label={file.name}>
      <button
        type="button"
        className={s.toggle}
        aria-label={playing ? t.pause : t.play}
        onClick={() => (playing ? audio.current?.pause() : void audio.current?.play())}
      >
        {playing ? <Pause aria-hidden /> : <Play aria-hidden />}
      </button>
      <div className={s.track}>
        {!voice && <span className={s.title}>{file.name}</span>}
        <div
          className={s.wave}
          role="slider"
          tabIndex={0}
          aria-label={t.position}
          aria-valuemin={0}
          aria-valuemax={Math.round(seconds)}
          aria-valuenow={Math.round(at)}
          aria-valuetext={clock(at) + " / " + clock(seconds)}
          onPointerDown={press}
          onPointerMove={press}
          onKeyDown={key}
        >
          {bars.map((loud, i) => (
            <i key={i} style={{ height: 12 + loud * 88 + "%" }} data-played={(at > 0 && i / BARS < at / seconds) || undefined} />
          ))}
        </div>
        <small className={s.time}>
          {clock(at)} / {clock(seconds)}
        </small>
      </div>
      <audio
        ref={audio}
        src={href}
        preload="metadata"
        onLoadedMetadata={(e) => Number.isFinite(e.currentTarget.duration) && know(e.currentTarget.duration)}
        onTimeUpdate={(e) => move(e.currentTarget.currentTime)}
        onPlay={(e) => {
          alone(e);
          play(true);
        }}
        onPause={() => play(false)}
        onEnded={() => move(0)}
      />
    </div>
  );
}

function Video({ file, href }: { file: ShownFile; href: string }) {
  const t = useCopy(copy);
  const video = useRef<HTMLVideoElement>(null);
  const [started, start] = useState(false);
  return (
    <CutFrame as="div" className={s.shown}>
      <video
        ref={video}
        // Asked for a moment, the browser paints the first picture.
        src={href + "#t=0.001"}
        controls={started}
        preload="metadata"
        playsInline
        aria-label={file.name}
        onPlay={(e) => {
          alone(e);
          start(true);
        }}
      />
      {!started && (
        <button type="button" className={s.toggle} aria-label={t.play + " " + file.name} onClick={() => void video.current?.play()}>
          <Play aria-hidden />
        </button>
      )}
    </CutFrame>
  );
}

function Picture({ file, href }: { file: ShownFile; href: string }) {
  const t = useCopy(copy);
  const [large, enlarge] = useState(false);
  return (
    <>
      <CutFrame as="button" type="button" className={s.shown} aria-label={t.open(file.name)} onClick={() => enlarge(true)}>
        <img src={href} alt={file.name} loading="lazy" />
      </CutFrame>
      {large && (
        <Modal className={s.large} aria-label={file.name} onClose={() => enlarge(false)}>
          <CutFrame as="div" className={s.shown}>
            <img src={href} alt={file.name} />
          </CutFrame>
          <div className={s.actions}>
            <CutFrame as="a" className={s.action} href={href} download={file.name} aria-label={t.download} title={t.download}>
              <Download aria-hidden />
            </CutFrame>
            <CutFrame as="button" type="button" className={s.action} aria-label={t.close} title={t.close} onClick={() => enlarge(false)}>
              <X aria-hidden />
            </CutFrame>
          </div>
        </Modal>
      )}
    </>
  );
}

/** Why a file was not taken, by the server's code. */
export const fileRefused = {
  en: (code: string) =>
    ({
      media_too_large: "The file is larger than 50 MB.",
      quota_exceeded: "The project has no space left for files.",
      paused: "Work is paused: files are not uploaded.",
      media_denied: "You may not attach files here.",
      media_not_found: "This file is not available.",
    })[code] ?? "The file did not upload.",
  ru: (code: string) =>
    ({
      media_too_large: "Файл больше 50 МБ.",
      quota_exceeded: "В проекте не осталось места для файлов.",
      paused: "Работа на паузе: файлы не загружаются.",
      media_denied: "Здесь нельзя прикреплять файлы.",
      media_not_found: "Этот файл недоступен.",
    })[code] ?? "Файл не загрузился.",
  "pt-BR": (code: string) =>
    ({
      media_too_large: "O arquivo tem mais de 50 MB.",
      quota_exceeded: "O projeto não tem mais espaço para arquivos.",
      paused: "O trabalho está pausado: arquivos não são enviados.",
      media_denied: "Você não pode anexar arquivos aqui.",
      media_not_found: "Este arquivo não está disponível.",
    })[code] ?? "O arquivo não foi enviado.",
};

type Props = {
  files: readonly ShownFile[];
  /** The address of a file; without one it is named and cannot be taken. */
  url: (id: string) => string | undefined;
  /** Pictures, video and sound get a download row of their own under them. */
  downloadable?: boolean;
  /** The address that tells the words of a voice message, shown under it. */
  words?: (id: string) => string | undefined;
  children?: ReactNode;
};

/** Files: pictures, video and sound play in place, the rest is a download. */
export function Files({ files, url, downloadable, words, children }: Props) {
  const t = useCopy(copy);
  const row = (f: ShownFile, href: string | undefined) => {
    const Icon = ICONS.find(([type]) => type.test(f.type))?.[1] ?? File;
    return (
      <CutFrame as="a" key={f.id} className={s.file} href={href} download={f.name} rel="noopener noreferrer" data-missing={!href || undefined}>
        <Icon aria-hidden />
        <span title={f.name}>{f.name}</span>
        <small>{byteSize(f.size, t.kb, t.mb)}</small>
        {/* Says that a press takes the file. */}
        {href && <Download aria-hidden />}
      </CutFrame>
    );
  };
  const one = (f: ShownFile) => {
    const href = url(f.id);
    const kind = href ? kindOf(f.type) : "file";
    if (!href || kind === "file") return row(f, href);
    const Shown = { image: Picture, video: Video, audio: Sound }[kind];
    const said = kind === "audio" ? words?.(f.id) : undefined;
    const shown = (
      <Fragment key={f.id}>
        <Shown file={f} href={href} />
        {said && <Words src={said} />}
      </Fragment>
    );
    return downloadable ? (
      <div key={f.id} className={s.kept}>
        {shown}
        {row(f, href)}
      </div>
    ) : (
      shown
    );
  };
  // Several pictures of one letter stand together as a grid.
  const tiles = downloadable ? [] : files.filter((f) => url(f.id) && kindOf(f.type) === "image");
  const grid = tiles.length > 1;
  return (
    <div className={s.files}>
      {grid && <div className={s.grid}>{tiles.map(one)}</div>}
      {files.filter((f) => !grid || !tiles.includes(f)).map(one)}
      {children}
    </div>
  );
}
