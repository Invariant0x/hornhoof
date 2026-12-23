import { useEffect, useState } from "react";
import type { TaskDepartments } from "@contract";
import { Select, type SelectOption } from "#controls";
import { useCopy } from "#locale";
import { copy } from "./copy";
import { choiceKey, chosen, loadChoices, type RepositoryChoice, type RepositoryRef } from "./repositories";

/**
 * The repositories the departments allow, read through the host's port when a new task's form opens. None
 * without the port, while it is read, or when it cannot be read: the form then offers no repository, as
 * before. Closing the form cancels the request.
 */
export function useRepositoryChoices(load: TaskDepartments | undefined, enabled: boolean): readonly RepositoryChoice[] {
  const [choices, setChoices] = useState<readonly RepositoryChoice[]>([]);
  useEffect(() => {
    if (!enabled || !load) return;
    const abort = new AbortController();
    void loadChoices(load, abort.signal).then((next) => {
      if (next && !abort.signal.aborted) setChoices(next);
    });
    return () => abort.abort();
  }, [enabled, load]);
  return choices;
}

/** «None», then each department's repositories together, each named with its department. */
export function repositoryOptions(choices: readonly RepositoryChoice[], none: string): SelectOption[] {
  const departments = [...new Set(choices.map((c) => c.departmentId))];
  return [
    { value: "", label: none },
    ...departments.flatMap((id) =>
      choices.filter((c) => c.departmentId === id).map((c) => ({ value: choiceKey(c), label: `${c.department} · ${c.name} · ${c.branch}` })),
    ),
  ];
}

/**
 * «Repository» of a new task: none (as before) or one of its department's list. One
 * full-width row of its own, so a narrow screen shows it whole.
 */
export function RepositoryField({
  choices,
  value,
  onChange,
  disabled,
}: {
  choices: readonly RepositoryChoice[];
  value?: RepositoryRef;
  onChange: (next: RepositoryRef | undefined) => void;
  disabled?: boolean;
}) {
  const t = useCopy(copy);
  if (!choices.length) return null;
  return (
    <label>
      {t.repository}
      <Select
        aria-label={t.repository}
        value={value ? choiceKey(value) : ""}
        disabled={disabled}
        onChange={(key) => onChange(chosen(choices, key))}
        options={repositoryOptions(choices, t.noRepository)}
      />
    </label>
  );
}
