import type { Language } from "#locale";

const en = {
  start: "Getting started",
  close: "Close",
  step: "Step {n} of {total}",
  officer: "First officer",
  title: ["Welcome aboard", "Profile and ship", "Connect a subscription"],
  begin: "Get started",
  name: "Your name",
  email: "Email",
  ship: "Ship name",
  back: "Back",
  next: "Continue",
  saving: "Saving…",
  subscription: "A random first officer joins once you connect.",
  skip: "Skip for now",
  later: "You can do this later in Team.",
  shipError: "2–32 characters: letters, numbers, spaces, hyphens.",
  nameError: "Enter your name.",
  emailError: "Check your email address.",
  conflict: "This profile exists. Sign in.",
  failed: "Couldn’t save. Check the connection and try again.",
};

export const introduction = {
  en,
  ru: {
    start: "Начало работы",
    close: "Закрыть",
    step: "Шаг {n} из {total}",
    officer: "Старпом",
    title: ["Добро пожаловать на борт", "Профиль и корабль", "Подключить подписку"],
    begin: "Начать",
    name: "Ваше имя",
    email: "Электронная почта",
    ship: "Название корабля",
    back: "Назад",
    next: "Далее",
    saving: "Сохраняю…",
    subscription: "После подключения придёт случайный старпом.",
    skip: "Пропустить",
    later: "Можно позже, в разделе «Команда».",
    shipError: "2–32 символа: буквы, цифры, пробел, дефис.",
    nameError: "Укажите имя.",
    emailError: "Проверьте адрес электронной почты.",
    conflict: "Профиль уже есть. Войдите.",
    failed: "Не удалось сохранить. Проверьте соединение и повторите.",
  },
  "pt-BR": {
    start: "Primeiros passos",
    close: "Fechar",
    step: "Etapa {n} de {total}",
    officer: "Imediato",
    title: ["Boas-vindas a bordo", "Perfil e nave", "Conectar uma assinatura"],
    begin: "Começar",
    name: "Seu nome",
    email: "E-mail",
    ship: "Nome da nave",
    back: "Voltar",
    next: "Continuar",
    saving: "Salvando…",
    subscription: "Depois de conectar, chega um imediato ao acaso.",
    skip: "Pular por agora",
    later: "Pode ser depois, em Equipe.",
    shipError: "2 a 32 caracteres: letras, números, espaços, hífens.",
    nameError: "Informe seu nome.",
    emailError: "Confira seu e-mail.",
    conflict: "Este perfil já existe. Entre.",
    failed: "Não foi possível salvar. Confira a conexão e tente de novo.",
  },
} satisfies Record<Language, typeof en>;

/** The step the guide opens on: the third (connect) when the captain is already known or onboarding is unfinished, else the first. */
export function guideStep(
  onboarded: boolean | undefined,
  user: { name?: string; email?: string } | null | undefined,
  hash: string,
): 1 | 3 {
  return (onboarded === false || (!!user?.name && !!user.email)) && hash !== "#welcome" ? 3 : 1;
}

/** The ship's name from the pinned hull: the typed name trimmed, else the current one. */
export const shipNameOf = (typed: string | undefined, current: string) => typed?.trim() || current;

/** Whether the guide opens by itself: the owner of a project that has not started, or an explicit `#welcome`. */
export const opensGuide = (owner: boolean, started: boolean, hash: string) => owner && (!started || hash === "#welcome");

/** The first officer's seat as the host knows it: held, empty (the host fills it) or gone. */
export type OfficerSeat = "present" | "seat" | "gone";

/** Where the wizard leads when it ends: to the first officer when a subscription is connected and the seat is not gone, else to the board. */
export function afterWizard(result: { connected: boolean; officer: OfficerSeat }): "officer" | "board" {
  return result.connected && result.officer !== "gone" ? "officer" : "board";
}
