// Adapted from Hornhoof V2 apps/web/src/ui/PlanPicker.tsx in single mode.
// Copyright (c) 2026 Ivan Korol. See Hornhoof-LICENSE.txt.
import { useId, useState, type FormEvent } from "react";
import { ArrowLeft, ArrowRight, ChevronDown } from "lucide-react";
import type { Directory, Machine } from "@contract";
import { Button, CutFrame, Field, Notice } from "#controls";
import { useCopy } from "#locale";
import { PLAN_PROVIDERS } from "./personal-plans";
import { draftFor, MODEL_PROVIDERS, PROVIDER_NAMES, type ProviderId } from "./catalog";
import { connectionCopy } from "./connectCopy";
import { ownerFor, type ErrorKey } from "./connectionFlow";
import { ProviderMark } from "./ProviderMark";
import s from "./connect.module.css";

type Props = {
  data: Directory;
  machines: readonly Machine[];
  initialMachine?: string;
  onPick: (provider: ProviderId, name: string, machineId?: string) => ErrorKey | undefined;
  onSkip?: () => void;
  onBack: () => void;
  busy: boolean;
  failure?: ErrorKey;
};

export function PlanPicker({
  data,
  machines,
  initialMachine,
  onPick,
  onSkip,
  onBack,
  busy,
  failure,
}: Props) {
  const t = useCopy(connectionCopy);
  const prefix = useId();
  const [picked, select] = useState<ProviderId>();
  const [edited, rename] = useState<string>();
  const [machineId, setMachine] = useState(initialMachine);
  const [error, setError] = useState<ErrorKey>();
  const [pending, setPending] = useState(false);
  const locked = busy || pending;
  const machine = machines.find((m) => m.id === (machineId ?? initialMachine));
  const showMachine = !onSkip && (data.machines.length > 1 || !machine);
  const name = edited ?? (picked ? draftFor(data, PROVIDER_NAMES[picked]).name : "");
  const issue = failure ?? (!machine ? "noInstallation" : error);

  function selectSingle(p: ProviderId) {
    select(p);
    rename(undefined);
    setError(undefined);
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    e.stopPropagation();
    if (locked || !picked || !machine || failure) return;
    const problem = onPick(picked, name, onSkip ? undefined : machine.id);
    setError(problem);
    if (!problem) setPending(true);
  }

  function choices(group: "personal" | "models", ids: readonly ProviderId[]) {
    return (
      <fieldset className={s.plans} disabled={locked} data-group={group}>
        <legend>{t[group]}</legend>
        {ids.map((p) => (
          <CutFrame as="label" key={p} className={s.plan} data-selected={picked === p}>
            <input
              type="radio"
              name="plan-provider"
              value={p}
              checked={picked === p}
              onChange={() => selectSingle(p)}
              aria-label={PROVIDER_NAMES[p]}
              aria-describedby={prefix + "-plan-" + p}
            />
            <ProviderMark provider={PROVIDER_NAMES[p]} />
            <b>{PROVIDER_NAMES[p]}</b>
            <span id={prefix + "-plan-" + p} className={s.hint}>
              {t.plans[p]}
            </span>
          </CutFrame>
        ))}
      </fieldset>
    );
  }

  return (
    <form className={s.picker} data-first={!!onSkip} aria-label={t.choose} onSubmit={submit}>
      {onSkip ? !failure && <p className={s.note}>{t.note}</p> : <h3>{t.choose}</h3>}
      {!failure && (
        <>
          {choices("personal", PLAN_PROVIDERS)}
          {choices("models", MODEL_PROVIDERS)}
          <div className={s.details} data-machines={showMachine}>
            <Field
              label={t.connectionName}
              disabled={!picked || locked}
              value={name}
              autoComplete="off"
              maxLength={60}
              placeholder={t.automatic}
              onChange={(e) => {
                rename(e.target.value);
                setError(undefined);
              }}
            />
            {showMachine && (
              <label className={s.machine}>
                {t.device}
                <select
                  aria-label={t.device}
                  value={machine?.id ?? ""}
                  disabled={locked}
                  onChange={(e) => {
                    setMachine(e.target.value);
                    setError(undefined);
                  }}
                >
                  {!machine && (
                    <option value="" disabled>
                      {t.offline}
                    </option>
                  )}
                  {machines.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.name}
                    </option>
                  ))}
                </select>
                <ChevronDown aria-hidden />
                {machine && (
                  <small>
                    {t.owner} · {ownerFor(data, machine)?.name}
                  </small>
                )}
              </label>
            )}
          </div>
        </>
      )}
      <Notice error>{issue && t[issue]}</Notice>
      <div className={s.actions} data-skip={!!onSkip} data-blocked={!!failure}>
        <Button onClick={onBack} disabled={locked}>
          <ArrowLeft aria-hidden />
          {t.back}
        </Button>
        {onSkip && (
          <Button onClick={onSkip} disabled={locked}>
            {t.skip}
          </Button>
        )}
        {!failure && (
          <Button
            variant="primary"
            type="submit"
            aria-busy={locked}
            disabled={locked || !picked || !machine}
          >
            {t.live}
            <ArrowRight aria-hidden />
          </Button>
        )}
      </div>
    </form>
  );
}
