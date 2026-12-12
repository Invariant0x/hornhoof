import { useState, type FormEvent } from 'react';
import { useT } from '../i18n';
import { PLAN_PROVIDERS, PROVIDER_NAMES, type PlanProvider } from '../providers';
import { BusyLabel } from './BusyLabel';
import { Edge } from './Edge';
import { ProviderMark } from './icons';

type Props = {
  onPick: (providers: PlanProvider[]) => void;
  onSkip?: () => void;
  skipLabel?: string;
  busy?: boolean;
  failure?: string;
  intro?: string;
  actionText?: (providers: PlanProvider[]) => string;
  single?: boolean;
};

export function PlanPicker({ onPick, onSkip, skipLabel, busy = false, failure = '', intro, actionText, single = false }: Props) {
  const t = useT();
  const [picked, setPicked] = useState<PlanProvider[]>([]);

  const toggle = (p: PlanProvider) => setPicked(list => (list.includes(p) ? list.filter(x => x !== p) : [...list, p]));

  const selectSingle = (p: PlanProvider) => setPicked([p]);

  const selected = PLAN_PROVIDERS.filter(p => picked.includes(p));

  function submit(e: FormEvent) {
    e.preventDefault();
    onPick(selected);
  }

  return (
    <Edge className="panel form-card" cut={12}>
      <div className="form-head">
        <h2 className="form-title">{t.subs.connectHeading}</h2>
        <p className="muted">{intro ?? t.subs.connectIntro}</p>
      </div>
      <form onSubmit={submit} className="form-grid connect-form">
        <fieldset className="plans">
          <legend className="sr">{t.subs.connectHeading}</legend>
          {PLAN_PROVIDERS.map(p => (
            <label key={p} className={picked.includes(p) ? 'plan on' : 'plan'}>
              <input type={single ? 'radio' : 'checkbox'} name={single ? 'plan-provider' : undefined} value={p} checked={picked.includes(p)} onChange={() => single ? selectSingle(p) : toggle(p)} aria-label={PROVIDER_NAMES[p]} aria-describedby={`plan-${p}`} />
              <ProviderMark provider={p} />
              <b>{PROVIDER_NAMES[p]}</b>
              <span id={`plan-${p}`} className="muted">{t.subs.plans[p]}</span>
            </label>
          ))}
        </fieldset>
        {failure && <p className="alert" role="alert">{failure}</p>}
        <div className="form-foot">
          <button className="btn" type="submit" aria-busy={busy} disabled={busy || picked.length === 0}>
            <BusyLabel busy={busy} idle={actionText ? actionText(selected) : t.subs.getCommand} working={t.subs.preparing} />
          </button>
          {onSkip && <button className="btn ghost" type="button" onClick={onSkip}>{skipLabel ?? t.subs.skip}</button>}
        </div>
      </form>
    </Edge>
  );
}
