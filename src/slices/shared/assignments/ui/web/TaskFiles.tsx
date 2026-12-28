import { useEffect, useRef, useState, type ChangeEvent } from "react";
import { Paperclip } from "lucide-react";
import { Button, Files, Notice, fileRefused } from "#controls";
import { useCopy } from "#locale";
import { MediaError, keepMedia, mediaUrl, threadFiles, uploadMedia, type ThreadFile } from "../../../message-media/ui/web";
import { copy } from "./copy";
import s from "./tracker.module.css";

const threadOf = (taskId: string) => "meeting:task/" + taskId;

/** Puts a file on a task for good: an upload alone is a draft that is swept. */
export async function attachToTask(taskId: string, file: File) {
  const sent = await uploadMedia(threadOf(taskId), file);
  await keepMedia(threadOf(taskId), sent.id);
}

/** What the task gave first, then what it used. */
export function TaskFileList({ taskId, files }: { taskId: string; files: readonly ThreadFile[] }) {
  const t = useCopy(copy);
  if (!files.length) return null;
  const url = (id: string) => {
    try {
      return mediaUrl(threadOf(taskId), id);
    } catch {
      return undefined;
    }
  };
  return (
    <>
      <h4>{t.files}</h4>
      {(["made", "used"] as const).map((from) => {
        const group = files.filter((f) => f.from === from);
        return group.length ? (
          <div key={from} className={s.fileGroup}>
            <small>{t[from]}</small>
            <Files files={group} url={url} downloadable />
          </div>
        ) : null;
      })}
    </>
  );
}

/** The files of a task and the way to put one on it. */
export default function TaskFiles({ taskId, changed, canAttach }: { taskId: string; changed?: number; canAttach: boolean }) {
  const t = useCopy(copy);
  const refused = useCopy(fileRefused);
  const input = useRef<HTMLInputElement>(null);
  const [files, setFiles] = useState<readonly ThreadFile[]>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const [added, setAdded] = useState(0);
  useEffect(() => {
    const stop = new AbortController();
    // A list that could not be read again stays as it was, with what is said below it.
    threadFiles(threadOf(taskId), stop.signal).then(setFiles, () => {});
    return () => stop.abort();
  }, [taskId, changed, added]);
  const pick = async (e: ChangeEvent<HTMLInputElement>) => {
    const chosen = Array.from(e.target.files ?? []);
    e.target.value = "";
    setBusy(true);
    setProblem("");
    for (const file of chosen) {
      try {
        await attachToTask(taskId, file);
      } catch (error) {
        const why = file.name + ": " + refused(error instanceof MediaError ? error.code : "");
        setProblem((said) => (said ? said + " " + why : why));
      }
    }
    setBusy(false);
    setAdded((n) => n + 1);
  };
  // A list that cannot be read shows nothing of the files at all.
  if (!files) return null;
  return (
    <div className={s.taskFiles}>
      <TaskFileList taskId={taskId} files={files} />
      {canAttach && (
        <>
          <Button type="button" variant="ghost" disabled={busy} onClick={() => input.current?.click()}>
            <Paperclip />
            {t.attach}
          </Button>
          <input ref={input} type="file" multiple hidden onChange={pick} />
        </>
      )}
      {problem && <Notice error>{problem}</Notice>}
    </div>
  );
}
