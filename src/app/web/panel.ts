export type Panel =
  | "invite"
  | "canon"
  | "brief"
  | "provider"
  | "phone"
  | "terminal"
  | "tasks"
  | "chat"
  | "crew"
  | "dashboard"
  | "settings"
  | "vault"
  | "hulls"
  | "ark"
  | "awakening"
  | "about"
  | "start"
  | "add";

/**
 * The window a panel is shown in. «О программе» opens from «Настройки» and is the same window: switching between
 * them keeps the window, so an unsaved settings draft survives «О программе» → «Назад».
 */
export const windowOf = (panel: Panel): Panel => (panel === "about" ? "settings" : panel);
