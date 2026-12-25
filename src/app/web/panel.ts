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
 * The window a panel is shown in. "About" opens from "Settings" and is the same window: switching between
 * them keeps it, so an unsaved settings draft survives going to "About" and back.
 */
export const windowOf = (panel: Panel): Panel => (panel === "about" ? "settings" : panel);
