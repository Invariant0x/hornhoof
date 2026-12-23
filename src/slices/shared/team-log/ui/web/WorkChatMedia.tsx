import { useEffect, useRef, useState, useSyncExternalStore, type ChangeEvent, type ClipboardEvent } from "react";
import { FileText, Paperclip, X } from "lucide-react";
import { Button } from "#controls";
import { useCopy } from "#locale";
import { AttachDialog } from "./AttachDialog";
import { MAX_FILES, kindOf, type MediaFile, type MediaPorts } from "./attachments";
import type { DeliveryNotes } from "./deliveryNotes";
import { VoiceRecorder, browserVoice, type VoiceState } from "./voice";
import type { ChatStore, Pending } from "./workChatState";
import { mediaCopy } from "./mediaCopy";
import s from "./workChatMedia.module.css";

/** What the server accepts; anything else it refuses with media_type_unsupported anyway. */
const ACCEPT = [
  "image/jpeg,image/png,image/webp,image/gif",
  "video/mp4,video/webm,video/quicktime",
  "audio/webm,audio/ogg,audio/mp4,audio/wav,audio/mpeg",
  "application/pdf,text/plain,text/markdown,text/csv,application/json",
].join(",");

function address(media: MediaPorts | undefined, thread: string, id: string) {
  try {
    return media?.url(thread, id);
  } catch {
    return undefined;
  }
}

const none = () => () => undefined;
const zero = () => 0;

/** What each file came to at the agent's CLI, one plain line per file the server told about. */
function Delivered({ files, thread, notes }: { files: readonly MediaFile[]; thread: string; notes?: DeliveryNotes }) {
  const t = useCopy(mediaCopy);
  useSyncExternalStore(notes?.subscribe ?? none, notes?.snapshot ?? zero, notes?.snapshot ?? zero);
  return files.map((f) => {
    const d = notes?.get(thread, f.id);
    return (
      d && (
        <small key={f.id} className={s.delivery} role="status" data-outcome={d.outcome}>
          {t.delivered(d.cli, d.outcome, f.name)}
        </small>
      )
    );
  });
}

type FilesProps = { files: readonly MediaFile[]; thread: string; media?: MediaPorts; notes?: DeliveryNotes };

/** The files of a sent letter: pictures, video and sound play in place, the rest is a download. */
export function Files({ files, thread, media, notes }: FilesProps) {
  const t = useCopy(mediaCopy);
  return (
    <div className={s.files}>
      {files.map((f) => {
        const url = address(media, thread, f.id);
        const kind = url ? kindOf(f.type) : "file";
        if (kind === "image")
          return (
            <a key={f.id} className={s.picture} href={url} target="_blank" rel="noopener noreferrer" aria-label={t.open(f.name)}>
              <img src={url} alt={f.name} loading="lazy" />
            </a>
          );
        if (kind === "video") return <video key={f.id} className={s.video} src={url} controls preload="metadata" aria-label={f.name} />;
        if (kind === "audio") return <audio key={f.id} className={s.audio} src={url} controls preload="metadata" aria-label={f.name} />;
        return (
          <a key={f.id} className={s.file} href={url} download={f.name} rel="noopener noreferrer" data-missing={!url || undefined}>
            <FileText aria-hidden />
            <span>{f.name}</span>
            <small>{t.size(f.size)}</small>
          </a>
        );
      })}
      <Delivered files={files} thread={thread} notes={notes} />
    </div>
  );
}

/** The composer's paste: the address of a project file becomes an attachment, anything else is typed as usual. */
export const pasteLink = (store: ChatStore, id: string) => (e: ClipboardEvent<HTMLTextAreaElement>) => {
  if (store.takeLink(id, e.clipboardData.getData("text/plain"))) e.preventDefault();
};

type TrayProps = { id: string; store: ChatStore };

/** Files waiting in the composer and the clip to add more. */
export function Tray({ id, store }: TrayProps) {
  const t = useCopy(mediaCopy);
  const input = useRef<HTMLInputElement>(null);
  // The conversation the choice was opened for: leaving it closes the choice.
  const [choosing, setChoosing] = useState<string>();
  const library = store.library(id);
  const files = store.thread(id).files;
  const can = store.canAttach(id);
  if (!can && !files.length) return null;
  const pick = (e: ChangeEvent<HTMLInputElement>) => {
    const chosen = Array.from(e.target.files ?? []).slice(0, MAX_FILES - files.length);
    e.target.value = "";
    for (const file of chosen) void store.attach(id, file);
  };
  return (
    <div className={s.tray}>
      {files.length > 0 && (
        <ul className={s.pending}>
          {files.map((f) => (
            <Chip key={f.key} file={f} onRemove={() => store.detach(id, f.key)} />
          ))}
        </ul>
      )}
      {can && (
        <div className={s.tools}>
          <Button
            variant="ghost"
            className={s.tool}
            aria-label={t.attach}
            title={t.attach}
            aria-haspopup={library && "dialog"}
            onClick={() => (library ? setChoosing(id) : input.current?.click())}
          >
            <Paperclip aria-hidden />
          </Button>
          <input ref={input} type="file" multiple accept={ACCEPT} hidden onChange={pick} />
        </div>
      )}
      {can && library && choosing === id && (
        <AttachDialog
          load={library}
          onDevice={() => {
            setChoosing(undefined);
            input.current?.click();
          }}
          onPick={(f) => {
            setChoosing(undefined);
            void store.take(id, { thread: f.thread, id: f.id }, f);
          }}
          onClose={() => setChoosing(undefined)}
        />
      )}
    </div>
  );
}

function Chip({ file, onRemove }: { file: Pending; onRemove: () => void }) {
  const t = useCopy(mediaCopy);
  // A pasted address says nothing about the file until the server answers, or ever if it refuses.
  const name = file.name || t.projectFile;
  return (
    <li className={s.chip} data-state={file.state}>
      <span className={s.name}>{name}</span>
      <small role={file.state === "failed" ? "alert" : undefined}>
        {file.state === "uploading" ? t.uploading : file.state === "failed" ? t.refused(file.error ?? "") : t.size(file.size)}
      </small>
      <Button variant="ghost" className={s.tool} aria-label={t.remove(name)} title={t.remove(name)} onClick={onRemove}>
        <X aria-hidden />
      </Button>
    </li>
  );
}

/** One recorder per mounted composer; the microphone is released when the composer goes away. */
export function useVoice() {
  const [voice] = useState(() => new VoiceRecorder(browserVoice()));
  useEffect(() => () => voice.dispose(), [voice]);
  const state = useSyncExternalStore(voice.subscribe, voice.state, voice.state);
  return { voice, state };
}

export function useSeconds(state: VoiceState) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (state.kind !== "recording") return;
    const timer = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(timer);
  }, [state.kind]);
  return state.kind === "recording" ? Math.max(0, Math.floor((now - state.since) / 1000)) : 0;
}
