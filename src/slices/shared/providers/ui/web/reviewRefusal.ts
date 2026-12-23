import { ApiError } from "#api";
import type { Copy, Language } from "#locale";

/**
 * A reviewer's turn the server refused before the model, because its packet could not be given:
 * 409 {error, code: "review_refused", reason} or 503 {code: "review_unavailable", reason}.
 */
export const REVIEW_REFUSALS = [
  "too_large",
  "non_text",
  "binary_files",
  "submodule_changes",
  "sensitive_files",
  "no_access",
  "no_packet",
  "copies_unavailable",
  "packet_facts_unavailable",
  "request_mismatch",
  "not_on_machine",
] as const;
export type ReviewRefusal = (typeof REVIEW_REFUSALS)[number];
const CODES = ["review_refused", "review_unavailable"];

const known = (value: unknown): value is ReviewRefusal => REVIEW_REFUSALS.some((reason) => reason === value);
/** A field the platform's ApiError keeps (code, reason), read only when it is a string. */
const field = (error: ApiError, name: "code" | "reason") => {
  const value: unknown = name in error ? Reflect.get(error, name) : undefined;
  return typeof value === "string" ? value : undefined;
};

/** The reason a reviewer's turn was refused, only for an ApiError of a review code with a known reason. */
export function reviewRefusal(error: unknown): ReviewRefusal | undefined {
  if (!(error instanceof ApiError)) return undefined;
  const code = field(error, "code");
  const reason = field(error, "reason");
  return code && CODES.includes(code) && known(reason) ? reason : undefined;
}

const phrases: Copy<Record<ReviewRefusal, string>> = {
  en: {
    too_large: "The changes are too large for the model. Split the task or review it yourself.",
    non_text: "The changes hold characters the model cannot take. Remove them or review the task yourself.",
    binary_files: "The model does not review binary files. Leave them out or review the task yourself.",
    submodule_changes: "The model does not review submodules. Review the task yourself.",
    sensitive_files: "The changes may hold secrets and were not sent to the model. Review the task yourself.",
    no_access: "The reviewer has no access to the changes. Check who reviews the task and what they may see.",
    no_packet: "Nothing has been handed in yet. Hand in the task's work first.",
    copies_unavailable: "The task's working copies did not answer. Try again later.",
    packet_facts_unavailable: "The review did not start: it could not be recorded. Try again later.",
    request_mismatch: "This request was already used for another task or turn. Start the turn again.",
    not_on_machine: "Reviews do not run on machines yet. Appoint a reviewer on the server or review the task yourself.",
  },
  ru: {
    too_large: "Изменения слишком велики для модели. Разбейте задачу или проверьте её сами.",
    non_text: "В изменениях есть символы, которые нельзя передать модели. Уберите их или проверьте задачу сами.",
    binary_files: "Модель не проверяет двоичные файлы. Уберите их или проверьте задачу сами.",
    submodule_changes: "Модель не проверяет подмодули. Проверьте задачу сами.",
    sensitive_files: "В изменениях могут быть секреты, модели они не отправлены. Проверьте задачу сами.",
    no_access: "У ревьюера нет доступа к изменениям. Проверьте, кто проверяет задачу и что ему видно.",
    no_packet: "Изменения ещё не сданы. Сначала сдайте работу по задаче.",
    copies_unavailable: "Рабочие копии задачи не ответили. Попробуйте позже.",
    packet_facts_unavailable: "Ревью не началось: его не удалось записать. Попробуйте позже.",
    request_mismatch: "Запрос уже использован в другой задаче или ходе. Начните ход заново.",
    not_on_machine: "Рецензия на машинах пока не работает. Назначьте рецензента на сервере или проверьте задачу сами.",
  },
  "pt-BR": {
    too_large: "As mudanças são grandes demais para o modelo. Divida a tarefa ou revise você mesmo.",
    non_text: "Há caracteres que não podem ir ao modelo. Remova-os ou revise a tarefa você mesmo.",
    binary_files: "O modelo não revisa arquivos binários. Deixe-os de fora ou revise a tarefa você mesmo.",
    submodule_changes: "O modelo não revisa submódulos. Revise a tarefa você mesmo.",
    sensitive_files: "As mudanças podem ter segredos e não foram enviadas ao modelo. Revise a tarefa você mesmo.",
    no_access: "O revisor não tem acesso às mudanças. Veja quem revisa a tarefa e o que pode ver.",
    no_packet: "Nada foi entregue ainda. Entregue o trabalho da tarefa primeiro.",
    copies_unavailable: "As cópias de trabalho não responderam. Tente mais tarde.",
    packet_facts_unavailable: "A revisão não começou: não pôde ser registrada. Tente mais tarde.",
    request_mismatch: "Este pedido já foi usado em outra tarefa ou turno. Comece o turno de novo.",
    not_on_machine: "A revisão ainda não roda em máquinas. Escolha um revisor no servidor ou revise você mesmo.",
  },
};

/** What happened and what to do, for a reason of a refused review. */
export function reviewRefusalPhrase(reason: unknown, language: Language): string | null {
  if (!known(reason)) return null;
  return phrases[language][reason];
}
