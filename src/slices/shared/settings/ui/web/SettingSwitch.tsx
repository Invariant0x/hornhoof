import { Button } from "#controls";
import type { ReactNode } from "react";
import s from "./settings.module.css";

/** A row of the settings that is on or off. */
export function SettingSwitch({ checked, icon, onClick, disabled, children }: {
  checked: boolean;
  icon: ReactNode;
  onClick: () => void;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <Button type="button" variant="ghost" className={s.switch} role="switch" aria-checked={checked}
      disabled={disabled} onClick={onClick}>
      {icon}
      {children}
      <i aria-hidden />
    </Button>
  );
}
