// The clip's choice where the host can attach a file the project already has: from this device, or one of the
// files sent in the project.

import { useEffect, useRef, useState } from "react";
import { FolderOpen, Upload } from "lucide-react";
import { Button, Window, Loading } from "#controls";
import { useCopy } from "#locale";
import type { MediaPorts, ProjectFile } from "./attachments";
import { mediaCopy } from "./mediaCopy";
import s from "./workChatMedia.module.css";

type Listed = readonly ProjectFile[] | "failed" | undefined;

type ListProps = { files: Listed; onPick: (file: ProjectFile) => void; onRetry: () => void };

/** The project's files as the server listed them: loading, failed, none or one button per file. */
export function ProjectList({ files, onPick, onRetry }: ListProps) {
  const t = useCopy(mediaCopy);
  if (files === undefined || files === "failed")
    return <Loading text={t.loading} error={files === "failed" && t.listFailed} onRetry={onRetry} />;
  if (!files.length) return <p role="status">{t.noFiles}</p>;
  return (
    <ul className={s.library}>
      {files.map((f) => {
        const size = t.size(f.size);
        const date = t.date(f.atMs);
        return (
          <li key={f.thread + "/" + f.id}>
            <Button variant="ghost" className={s.stored} aria-label={f.name + ", " + size + ", " + date} onClick={() => onPick(f)}>
              <span className={s.name}>{f.name}</span>
              <small>{size + " · " + date}</small>
            </Button>
          </li>
        );
      })}
    </ul>
  );
}

type Props = {
  load: NonNullable<MediaPorts["files"]>;
  onDevice: () => void;
  onPick: (file: ProjectFile) => void;
  onClose: () => void;
};

export function AttachDialog({ load, onDevice, onPick, onClose }: Props) {
  const t = useCopy(mediaCopy);
  const [ask] = useState(() => load);
  const [inProject, setInProject] = useState(false);
  const [files, setFiles] = useState<Listed>();
  const [attempt, setAttempt] = useState(0);
  const content = useRef<HTMLDivElement>(null);
  const [opener] = useState(() => document.activeElement);
  // Closed, the choice gives the keyboard back to the clip that opened it.
  useEffect(() => () => (opener as HTMLElement | null)?.focus(), [opener]);
  // Inside, a view replaces the button that led to it, so the keyboard goes on from the view itself.
  useEffect(() => content.current?.focus(), [inProject, attempt]);
  useEffect(() => {
    if (!inProject) return;
    const abort = new AbortController();
    setFiles(undefined);
    ask(abort.signal).then(
      (found) => {
        if (!abort.signal.aborted) setFiles(found);
      },
      () => {
        if (!abort.signal.aborted) setFiles("failed");
      },
    );
    return () => abort.abort();
  }, [ask, inProject, attempt]);
  return (
    <Window size="note" title={t.attach} onClose={onClose} back={inProject ? () => setInProject(false) : undefined}>
      <div ref={content} tabIndex={-1} className={s.choices}>
        {inProject ? (
          <ProjectList files={files} onPick={onPick} onRetry={() => setAttempt((n) => n + 1)} />
        ) : (
          <>
            <Button onClick={onDevice}>
              <Upload aria-hidden />
              {t.fromDevice}
            </Button>
            <Button onClick={() => setInProject(true)}>
              <FolderOpen aria-hidden />
              {t.fromProject}
            </Button>
          </>
        )}
      </div>
    </Window>
  );
}
