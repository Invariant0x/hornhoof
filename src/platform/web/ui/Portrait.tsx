import type { ReactNode } from "react";
import { WorkSign } from "./AtWork";
import s from "./portrait.module.css";

/** Initials of a name, for a face without a picture. */
export function initials(name: string) {
  return (
    name
      .trim()
      .split(/\s+/)
      .slice(0, 2)
      .map((word) => Array.from(word)[0] ?? "")
      .join("")
      .toUpperCase() || "·"
  );
}

type Props = {
  name: string;
  image?: string;
  /** The place of this face on a sheet of faces; `sheet` is how large the sheet is against one face. */
  position?: string;
  sheet?: "300%" | "500%";
  online?: boolean;
  /** At work right now: the sign of work, in the place of the online dot. */
  working?: boolean;
  /** The size is the place's: `--portrait` and `--initial`. */
  className?: string;
  /** What stands for the missing picture instead of the initials. */
  children?: ReactNode;
};

export function Portrait({ name, image, position, sheet = "300%", online, working, className = "", children }: Props) {
  return (
    <span className={`${s.face} ${className}`} aria-hidden data-online={(online && !working) || undefined}>
      {image ? (
        <span
          className={s.photo}
          style={{
            backgroundImage: "url(" + JSON.stringify(image) + ")",
            backgroundPosition: position ?? "center",
            backgroundSize: position ? `${sheet} ${sheet}` : "cover",
          }}
        />
      ) : (
        (children ?? initials(name))
      )}
      {working && <WorkSign />}
    </span>
  );
}
