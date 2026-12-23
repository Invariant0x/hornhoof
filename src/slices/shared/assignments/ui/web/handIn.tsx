import { useEffect, useState } from "react";
import { RotateCw } from "lucide-react";
import { Button, Notice } from "#controls";
import { useCopy, type Copy } from "#locale";
import type { HandIn, WorkItem } from "@contract";
import s from "./tracker.module.css";

/** F91: the reasons the server gives for work it did not hand in; any other is said in general words. */
type Reason =
  | "boundary_unavailable"
  | "git_unavailable"
  | "bundle_too_large"
  | "bundle_failed"
  | "no_room"
  | "repository_changed"
  | "busy"
  | "forbidden"
  | "no_bundle"
  | "wrong_commit"
  | "invalid_bundle"
  | "not_on_base"
  | "unsafe_path"
  | "copies_unavailable"
  | "storage"
  | "no_task"
  | "no_criteria"
  | "no_manager"
  | "manager_unknown"
  | "manager_excluded"
  | "no_copy"
  | "removed";

type Words = Record<Reason, string> & {
  general: string;
  retry: string;
  retrying: string;
  retryFailed: string;
  unsaved: string;
  unchanged: string;
};

const en: Words = {
  general: "The work was not handed in.",
  boundary_unavailable: "The agent's isolation is unavailable — not handed in, changes kept in the copy.",
  git_unavailable: "Git is unavailable on the server — not handed in, changes kept in the copy.",
  bundle_too_large: "The changes are too large to hand in — not handed in, changes kept in the copy.",
  bundle_failed: "The changes could not be packed — not handed in, changes kept in the copy.",
  no_room: "There is not enough disk space — not handed in, changes kept in the copy.",
  repository_changed: "The task's repository changed — not handed in, changes kept in the copy.",
  busy: "The task's branch is busy with another step — not handed in, changes kept in the copy.",
  forbidden: "There is no right to hand in this task's work — the changes stay in the copy.",
  no_bundle: "No changes reached the server — not handed in, changes kept in the copy.",
  wrong_commit: "The changes are not on the task's commit — not handed in, changes kept in the copy.",
  invalid_bundle: "The changes failed the check — not handed in, changes kept in the copy.",
  not_on_base: "The changes do not start from the task's base — not handed in, changes kept in the copy.",
  unsafe_path: "The copy's folder is not safe — not handed in, changes kept in the copy.",
  copies_unavailable: "The task's copies are unavailable — not handed in, changes kept in the copy.",
  storage: "The server could not save the changes — not handed in, changes kept in the copy.",
  no_task: "The task is no longer on the board.",
  no_criteria: "The task has no acceptance criteria — fill them in and retry the hand-in.",
  no_manager: "The executor has no manager, or the task has no executor — assign one and retry the hand-in.",
  manager_unknown: "The executor's manager is no longer in the crew — pick an existing manager and retry the hand-in.",
  manager_excluded: "The executor's manager is excluded — assign another manager or bring this one back, then retry the hand-in.",
  no_copy: "The task has no prepared copy or no committed work yet — prepare the copy and run the executor's turn again.",
  removed: "The task's copy was removed — prepare it again and run the executor's turn.",
  retry: "Retry hand-in",
  retrying: "Handing in…",
  retryFailed: "The hand-in could not be retried. Try again.",
  unsaved: "The result of the hand-in could not be saved",
  unchanged: "No new commits.",
};

const ru: Words = {
  general: "Работа не сдана.",
  boundary_unavailable: "Изоляция агента недоступна — не сдано, изменения в копии",
  git_unavailable: "Git на сервере недоступен — не сдано, изменения в копии",
  bundle_too_large: "Изменения слишком велики для сдачи — не сдано, изменения в копии",
  bundle_failed: "Изменения не удалось упаковать — не сдано, изменения в копии",
  no_room: "Не хватает места на диске — не сдано, изменения в копии",
  repository_changed: "Репозиторий задачи изменился — не сдано, изменения в копии",
  busy: "Ветка задачи занята другим шагом — не сдано, изменения в копии",
  forbidden: "Нет права сдать работу по этой задаче — изменения в копии",
  no_bundle: "Изменения не дошли до сервера — не сдано, изменения в копии",
  wrong_commit: "Изменения не на коммите задачи — не сдано, изменения в копии",
  invalid_bundle: "Изменения не прошли проверку — не сдано, изменения в копии",
  not_on_base: "Изменения начинаются не от базы задачи — не сдано, изменения в копии",
  unsafe_path: "Папка копии небезопасна — не сдано, изменения в копии",
  copies_unavailable: "Копии задач недоступны — не сдано, изменения в копии",
  storage: "Сервер не смог сохранить изменения — не сдано, изменения в копии",
  no_task: "Задачи больше нет на доске.",
  no_criteria: "У задачи нет критерия готовности — впишите его и повторите сдачу",
  no_manager: "У исполнителя нет руководителя или у задачи нет исполнителя — назначьте и повторите сдачу",
  manager_unknown: "Руководителя исполнителя больше нет в экипаже — выберите существующего и повторите сдачу",
  manager_excluded: "Руководитель исполнителя исключён — назначьте другого или верните этого, затем повторите сдачу",
  no_copy: "У задачи нет подготовленной копии или в ней ещё нет сделанной работы — подготовьте копию и запустите ход исполнителя заново",
  removed: "Копия задачи удалена — подготовьте её заново и запустите ход исполнителя",
  retry: "Повторить сдачу",
  retrying: "Сдаём…",
  retryFailed: "Повторить сдачу не удалось. Попробуйте ещё раз.",
  unsaved: "Не удалось сохранить результат сдачи",
  unchanged: "Новых коммитов нет.",
};

const pt: Words = {
  general: "O trabalho não foi entregue.",
  boundary_unavailable: "O isolamento do agente está indisponível — não entregue, alterações na cópia.",
  git_unavailable: "O Git está indisponível no servidor — não entregue, alterações na cópia.",
  bundle_too_large: "As alterações são grandes demais para entregar — não entregue, alterações na cópia.",
  bundle_failed: "Não foi possível empacotar as alterações — não entregue, alterações na cópia.",
  no_room: "Não há espaço em disco suficiente — não entregue, alterações na cópia.",
  repository_changed: "O repositório da tarefa mudou — não entregue, alterações na cópia.",
  busy: "O ramo da tarefa está ocupado com outra etapa — não entregue, alterações na cópia.",
  forbidden: "Não há permissão para entregar o trabalho desta tarefa — as alterações ficaram na cópia.",
  no_bundle: "As alterações não chegaram ao servidor — não entregue, alterações na cópia.",
  wrong_commit: "As alterações não estão no commit da tarefa — não entregue, alterações na cópia.",
  invalid_bundle: "As alterações não passaram na verificação — não entregue, alterações na cópia.",
  not_on_base: "As alterações não partem da base da tarefa — não entregue, alterações na cópia.",
  unsafe_path: "A pasta da cópia não é segura — não entregue, alterações na cópia.",
  copies_unavailable: "As cópias das tarefas estão indisponíveis — não entregue, alterações na cópia.",
  storage: "O servidor não conseguiu salvar as alterações — não entregue, alterações na cópia.",
  no_task: "A tarefa não está mais no quadro.",
  no_criteria: "A tarefa não tem critérios de aceitação — preencha-os e repita a entrega.",
  no_manager: "O executor não tem gestor, ou a tarefa não tem executor — atribua um e repita a entrega.",
  manager_unknown: "O gestor do executor não está mais na equipe — escolha um gestor existente e repita a entrega.",
  manager_excluded: "O gestor do executor foi excluído — atribua outro gestor ou traga este de volta, depois repita a entrega.",
  no_copy: "A tarefa não tem cópia preparada ou ainda não tem trabalho registrado — prepare a cópia e execute o turno do executor novamente.",
  removed: "A cópia da tarefa foi removida — prepare-a novamente e execute o turno do executor.",
  retry: "Repetir entrega",
  retrying: "Entregando…",
  retryFailed: "Não foi possível repetir a entrega. Tente novamente.",
  unsaved: "Não foi possível salvar o resultado da entrega",
  unchanged: "Sem commits novos.",
};

export const handInWords: Copy<Words> = { en, ru, "pt-BR": pt };

const reasons: readonly Reason[] = [
  "boundary_unavailable",
  "git_unavailable",
  "bundle_too_large",
  "bundle_failed",
  "no_room",
  "repository_changed",
  "busy",
  "forbidden",
  "no_bundle",
  "wrong_commit",
  "invalid_bundle",
  "not_on_base",
  "unsafe_path",
  "copies_unavailable",
  "storage",
  "no_task",
  "no_criteria",
  "no_manager",
  "manager_unknown",
  "manager_excluded",
  "no_copy",
  "removed",
];

/** Refusals a retry of the hand-in cannot mend: the task is gone, or there is no work in a copy to hand in
 * (a new turn is needed). Their card offers no retry. */
const needsTurn: readonly Reason[] = ["no_task", "no_copy", "removed"];

/** Whether retrying the hand-in can help after this refusal (an unknown reason: it may). */
export function retryHelps(handIn: HandIn): boolean {
  return !needsTurn.some((reason) => reason === handIn.reason);
}

function isReason(reason: string): reason is Reason {
  return reasons.some((known) => known === reason);
}

/** Whether the client was told the work of the last turn is in the task's branch (`taken` or `unchanged`).
 * Shown only: the server decides nothing on it. */
export function handedIn(task: Pick<WorkItem, "handIn">): boolean {
  const outcome = task.handIn?.outcome;
  return outcome === "taken" || outcome === "unchanged";
}

/** What to tell the owner about a refused hand-in, in words only (never the code). */
export function handInText(words: Words, handIn: HandIn): string {
  const reason = handIn.reason;
  return reason !== undefined && isReason(reason) ? words[reason] : words.general;
}

/** The tasks with `task` carrying `handIn`, or `undefined` when its result changed meanwhile (then the answer
 * is about work that is no longer the task's result, and nothing is written). Nothing else of the task
 * changes: the prepared work and its result stay as they are. */
export function withHandIn(items: readonly WorkItem[], task: WorkItem, handIn: HandIn): WorkItem[] | undefined {
  const was = task.output;
  const output = items.find((item) => item.id === task.id)?.output;
  if (!was || !output || output.text !== was.text || output.agentId !== was.agentId || output.at !== was.at)
    return undefined;
  return items.map((item) => (item.id === task.id ? { ...item, handIn } : item));
}

/** `unsaved`: the answer came, but saving it into the task was refused or failed. */
export type RetryResult = "done" | "busy" | "cancelled" | "failed" | "unsaved";

/** One retry of a hand-in at a time, its save included; after `cancel` (the card closed) an answer is never
 * applied. A failed retry or save leaves it free for the next press. */
export function handInRetrier() {
  let busy = false;
  let epoch = 0;
  return {
    async retry(
      ask: () => Promise<HandIn>,
      apply: (handIn: HandIn) => boolean | Promise<boolean>,
    ): Promise<RetryResult> {
      if (busy) return "busy";
      busy = true;
      const mine = epoch;
      try {
        let handIn: HandIn;
        try {
          handIn = await ask();
        } catch {
          return mine === epoch ? "failed" : "cancelled";
        }
        if (mine !== epoch) return "cancelled";
        const saved = await Promise.resolve(apply(handIn)).catch(() => false);
        if (mine !== epoch) return "cancelled";
        return saved ? "done" : "unsaved";
      } finally {
        busy = false;
      }
    },
    cancel() {
      epoch += 1;
    },
  };
}

/** What the card needs to retry a hand-in: ask the host (no turn of the agent), then save the answer into
 * the task (`false`: not saved). */
export type HandInRetry = {
  ask: (task: WorkItem) => Promise<HandIn>;
  apply: (task: WorkItem, handIn: HandIn) => boolean | Promise<boolean>;
};

/** A refused hand-in in the task's card: what happened, in words, and the retry when the host offers it. */
export function HandInStatus({ item, retry, locked }: { item: WorkItem; retry?: HandInRetry; locked: boolean }) {
  const t = useCopy(handInWords);
  const [retrier] = useState(handInRetrier);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<"retry" | "save" | null>(null);
  useEffect(() => () => retrier.cancel(), [retrier]);
  const handIn = item.handIn;
  // The agent's words may tell of a commit that never came: the owner is told what the server saw.
  if (handIn?.outcome === "unchanged" && item.repository) return <Notice>{t.unchanged}</Notice>;
  if (!handIn || handIn.outcome !== "refused") return null;
  const press = async () => {
    if (!retry) return;
    setBusy(true);
    setFailed(null);
    const result = await retrier.retry(
      () => retry.ask(item),
      (next) => retry.apply(item, next),
    );
    if (result === "cancelled" || result === "busy") return;
    setBusy(false);
    setFailed(result === "failed" ? "retry" : result === "unsaved" ? "save" : null);
  };
  return (
    <div className={s.runError} data-hand-in="refused">
      <Notice error>{handInText(t, handIn)}</Notice>
      {retry && retryHelps(handIn) && (
        <Button variant="secondary" disabled={locked || busy} onClick={() => void press()}>
          <RotateCw />
          {busy ? t.retrying : t.retry}
        </Button>
      )}
      {failed && <p role="alert">{failed === "save" ? t.unsaved : t.retryFailed}</p>}
    </div>
  );
}
