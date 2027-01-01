import { useEffect, useRef, useState } from "react";
import { LoaderCircle, RotateCcw } from "lucide-react";
import { Button, Select } from "#controls";
import { useCopy } from "#locale";
import type { Connection, CrewPanelProps, Member, ModelOption } from "@contract";
import { profileCopy } from "./profileCopy";
import { afterTerminal, nextFacts, showFacts, type Seen } from "./factsReader";
import { runsOn, type Facts, type RunsOn } from "./runsOn";
import s from "./profile.module.css";

type Props = Pick<CrewPanelProps, "loadRuntime" | "terminalOpen"> & {
  member: Member;
  /** The member is the first officer. */
  officer: boolean;
  provider?: string;
  /** The models the card offers: what the subscription listed. */
  options: readonly ModelOption[];
  /** The live subscription of an active agent; without it no facts are read. */
  account?: Connection;
  loading: boolean;
  failed: boolean;
  retry: () => void;
  locked: boolean;
  patch: (fields: Partial<Member>) => void;
};

/** What the session said: read each time the card is shown and when the live terminal over it closes (F46), for its
 * own agent only; never on a clock. The facts told before stay shown while it reads again. */
function useFacts(loadRuntime: Props["loadRuntime"], account: Connection | undefined, agentId: string, terminalOpen: boolean) {
  const key = loadRuntime && account?.profileId ? account.id + "\0" + account.profileId + "\0" + agentId : "";
  const [facts, setFacts] = useState<{ key: string; value: Facts }>({ key: "", value: {} });
  const [seen, see] = useState<Seen>({ open: terminalOpen, round: 0 });
  const now = afterTerminal(seen, terminalOpen);
  if (now !== seen) see(now);
  const round = now.round;
  const current = useRef(account);
  current.current = account;
  useEffect(() => {
    const live = current.current;
    if (!key || !loadRuntime || !live) return;
    return showFacts(
      key,
      round,
      (signal) => loadRuntime(live, agentId, signal),
      (value) => setFacts((prev) => nextFacts(prev, key, value)),
    );
  }, [key, loadRuntime, agentId, round]);
  return facts.key === key && key ? facts.value : undefined;
}

type Words = typeof profileCopy.en;
const levelName = (text: Words, key: string) => (text.levels as Record<string, string>)[key] ?? key;

type FieldsProps = Pick<Props, "options" | "locked" | "loading" | "patch"> & { shown: RunsOn };
type Choice = { value: string; label: string };

function Pick({ label, value, choices, busy, pick }: {
  label: string; value?: Choice; choices: Choice[]; busy: boolean; pick: (value: string) => void;
}) {
  if (!value && !choices.length) return null;
  if (value && !choices.some((choice) => choice.value === value.value)) choices = [...choices, value];
  return (
    <label>
      {label}
      {value && choices.length === 1 ? (
        <span className={s.modelText} aria-label={label}>{value.label}</span>
      ) : (
        <Select
          aria-label={label}
          disabled={busy}
          value={value?.value ?? ""}
          options={value ? choices : [{ value: "", label: "—", disabled: true }, ...choices]}
          onChange={(next) => next && pick(next)}
        />
      )}
    </label>
  );
}

export function ModelFields({ shown, options, locked, loading, patch }: FieldsProps) {
  const text = useCopy(profileCopy);
  const level = (key: string) => ({ value: key, label: levelName(text, key) });
  const { model, effort } = shown;
  if (!model && !options.length && !effort && !shown.levels.length)
    return loading ? <LoaderCircle className={s.modelLoading} role="status" aria-label={text.model} /> : null;
  return (
    <div className={s.fields} aria-busy={loading || undefined}>
      <Pick
        label={text.model}
        value={model && { value: model.id, label: model.name }}
        choices={options.map(({ id, name }) => ({ value: id, label: name }))}
        busy={locked || loading}
        pick={(value) => patch({ model: value })}
      />
      <Pick
        label={text.reasoning}
        value={effort ? level(effort) : undefined}
        choices={shown.levels.map(level)}
        busy={locked || loading}
        pick={(value) => patch({ effort: value as Member["effort"] })}
      />
    </div>
  );
}

/** The model and effort of an agent's card, concrete as in V1 and as its CLI says them (F46). A value nobody knows yet
 * is said so, never "automatic" and never guessed. */
export function CardModel({ member, officer, provider, options, account, loadRuntime, terminalOpen = false, loading, failed, retry, locked, patch }: Props) {
  const text = useCopy(profileCopy);
  const told = useFacts(loadRuntime, account, member.id, terminalOpen);
  const shown = runsOn(member, provider, options, told, officer);
  return (
    <>
      <ModelFields shown={shown} options={options} locked={locked} loading={loading} patch={patch} />
      {failed && (
        <Button variant="ghost" className={s.compact} disabled={locked} onClick={retry} title={text.modelsUnavailable} aria-label={text.retry}>
          <RotateCcw />
        </Button>
      )}
    </>
  );
}
