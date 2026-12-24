import { ApiError } from "#api";
import { Field, Notice } from "#controls";
import type { labels } from "./labels";

/** The host's rule for a ship name: the name without outer spaces, or undefined when it does not pass. */
export type CheckName = (typed: string) => string | undefined;

type Words = (typeof labels)["en"];

/** The pin window asks for the name only when a project is still to be made and the draft holds none that passes. */
export function needsName({
  finalizeRequired,
  draftName,
  checkName,
}: {
  finalizeRequired: boolean;
  draftName: string | undefined;
  checkName: CheckName | undefined;
}): boolean {
  return Boolean(checkName && finalizeRequired && !checkName(draftName ?? ""));
}

export type PinOutcome = "done" | "badName" | { selectFailed: unknown } | { startFailed: unknown };

/** One press of the window's button: the name is checked first, a pinned hull is not selected again, then the project. */
export async function finishPin<S>(run: {
  asked: boolean;
  typed: string;
  draftName?: string;
  checkName?: CheckName;
  pinned?: S;
  select: () => Promise<S>;
  start: (state: S, shipName: string | undefined) => Promise<void> | void;
}): Promise<PinOutcome> {
  const name = run.asked ? run.checkName?.(run.typed) : run.draftName;
  if (run.asked && !name) return "badName";
  let state: S;
  try {
    state = run.pinned ?? (await run.select());
  } catch (error) {
    return { selectFailed: error };
  }
  try {
    await run.start(state, name);
  } catch (error) {
    return { startFailed: error };
  }
  return "done";
}

/** Why the project was not saved: the server's reason when it answered, the connection when nothing did. */
export function startRefusal(error: unknown, t: Words): string {
  const answer = [error, error instanceof Error ? error.cause : undefined].find((e) => e instanceof ApiError);
  return answer ? t.pinGateRefused.replace("{reason}", () => answer.message) : t.pinGateFinalizeFailed;
}

export function ShipNameField({
  t,
  headed,
  value,
  invalid,
  disabled,
  onChange,
  onSubmit,
}: {
  t: Words;
  /** The window's heading already says what to type: the label stays for a screen reader only. */
  headed?: boolean;
  value: string;
  invalid: boolean;
  disabled: boolean;
  onChange: (value: string) => void;
  onSubmit: () => void;
}) {
  return (
    <form
      onSubmit={(event) => {
        event.preventDefault();
        onSubmit();
      }}
    >
      <Field
        label={headed ? "" : t.shipNameLabel}
        aria-label={t.shipNameLabel}
        maxLength={32}
        autoComplete="off"
        value={value}
        disabled={disabled}
        aria-invalid={invalid}
        onChange={(event) => onChange(event.currentTarget.value)}
      />
      {invalid && <Notice error>{t.shipNameInvalid}</Notice>}
    </form>
  );
}
