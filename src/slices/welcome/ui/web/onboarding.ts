import type { Language } from "#locale";

const en = {
  start: "Getting started",
  close: "Close",
  step: "Step {n} of {total}",
  officer: "First officer",
  title: ["Welcome aboard", "Profile and ship", "Connect a subscription"],
  greeting: "Let’s set up your profile and name your ship. Your first officer joins when you connect a subscription.",
  begin: "Get started",
  name: "Your name",
  nameHint: "Captain’s name",
  email: "Email",
  ship: "Ship name",
  shipDefault: "Keel",
  back: "Back",
  next: "Continue",
  saving: "Saving…",
  subscription: "Connect a subscription to bring your first officer aboard. They are chosen at random.",
  skip: "Skip for now",
  later: "You can connect it later in Crew.",
  shipError: "Use 2–32 letters, numbers, spaces or hyphens for the ship name.",
  nameError: "Enter your name.",
  emailError: "Check your email address.",
  conflict: "This profile already exists. Sign in to continue.",
  failed: "We couldn’t save your profile. Check the connection and try again.",
};

export const introduction = {
  en,
  ru: {
    start: "Начало работы",
    close: "Закрыть",
    step: "Шаг {n} из {total}",
    officer: "Старпом",
    title: ["Добро пожаловать на борт", "Профиль и корабль", "Подключить подписку"],
    greeting: "Заполним профиль и назовём корабль. Старпом придёт на борт, когда вы подключите подписку.",
    begin: "Начать",
    name: "Ваше имя",
    nameHint: "Имя капитана",
    email: "Электронная почта",
    ship: "Название корабля",
    shipDefault: "Киль",
    back: "Назад",
    next: "Далее",
    saving: "Сохраняю…",
    subscription: "Подключите подписку, чтобы на борту появился старпом. Он выбирается случайно.",
    skip: "Пропустить",
    later: "Подключить можно позже в разделе «Экипаж».",
    shipError: "В названии нужно от 2 до 32 символов. Подойдут буквы, цифры, пробел и дефис.",
    nameError: "Укажите своё имя.",
    emailError: "Проверьте адрес электронной почты.",
    conflict: "Такой профиль уже есть. Войдите, чтобы продолжить.",
    failed: "Не удалось сохранить профиль. Проверьте соединение и попробуйте ещё раз.",
  },
  "pt-BR": {
    start: "Primeiros passos",
    close: "Fechar",
    step: "Etapa {n} de {total}",
    officer: "Imediato",
    title: ["Boas-vindas a bordo", "Perfil e nave", "Conectar uma assinatura"],
    greeting: "Vamos preencher seu perfil e dar um nome à nave. O imediato embarca quando você conectar uma assinatura.",
    begin: "Começar",
    name: "Seu nome",
    nameHint: "Nome do capitão",
    email: "E-mail",
    ship: "Nome da nave",
    shipDefault: "Keel",
    back: "Voltar",
    next: "Continuar",
    saving: "Salvando…",
    subscription: "Conecte uma assinatura para trazer o imediato a bordo. Ele é escolhido ao acaso.",
    skip: "Pular por agora",
    later: "Você pode conectar depois em Tripulação.",
    shipError: "Use de 2 a 32 letras, números, espaços ou hífens no nome da nave.",
    nameError: "Informe seu nome.",
    emailError: "Confira seu e-mail.",
    conflict: "Este perfil já existe. Entre para continuar.",
    failed: "Não foi possível salvar o perfil. Confira a conexão e tente de novo.",
  },
} satisfies Record<Language, typeof en>;

const defaults = [introduction.ru.shipDefault, introduction.en.shipDefault];

export function defaultShip(language: Language): string {
  return language === "ru" ? introduction.ru.shipDefault : introduction.en.shipDefault;
}

// Подставляет имя по умолчанию только в пустое поле или вместо встроенного
// имени другого языка. Имена, выбранные пользователем, не меняются.
export function resolveShip(current: string, language: Language): string {
  const value = current.trim();
  if (!value || defaults.includes(value)) return defaultShip(language);
  return current;
}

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
