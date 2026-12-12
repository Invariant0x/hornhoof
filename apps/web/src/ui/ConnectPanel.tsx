import { useState } from 'react';
import { api } from '../api';
import { errorText, useT } from '../i18n';
import type { SubView } from '../types';
import type { PlanProvider } from '../providers';
import { CommandBox, toActiveCommand, type ActiveCommand } from './CommandBox';
import { Edge } from './Edge';
import { PlanPicker } from './PlanPicker';

type Props = { onDone: () => void; onCommand?: (shown: ActiveCommand, subscriptions: SubView[]) => void; onSkip?: () => void; skipLabel?: string };

const applyConnected = (res: { id?: string; command: string; expiresAt?: string; subscriptions?: SubView[] }, onCommand: Props['onCommand'], setCommand: (c: string) => void) =>
  onCommand ? onCommand(toActiveCommand(res), res.subscriptions ?? []) : setCommand(res.command);

/* Tick the plans, get one install command for all of them. */
export function ConnectPanel({ onDone, onCommand, onSkip, skipLabel }: Props) {
  const t = useT();
  const [command, setCommand] = useState<string | null>(null);
  const [failure, setFailure] = useState('');
  const [busy, setBusy] = useState(false);

  async function submit(providers: PlanProvider[]) {
    setBusy(true);
    setFailure('');
    try {
      const res = await api.post<{ id?: string; command: string; expiresAt?: string; subscriptions: SubView[] }>('/api/subscriptions/connect', { providers });
      applyConnected(res, onCommand, setCommand);
    } catch (err) {
      setFailure(errorText(t, err));
    } finally {
      setBusy(false);
    }
  }

  if (command) {
    return (
      <Edge className="panel form-card" cut={12}>
        <div className="form-head">
          <h2 className="form-title">{t.subs.connectHeading}</h2>
        </div>
        <CommandBox command={command} run={t.subs.runThis} />
        <p className="muted">{t.subs.joinOnce}</p>
        <div className="form-foot">
          <button className="btn" type="button" onClick={onDone}>{t.common.done}</button>
        </div>
      </Edge>
    );
  }

  return (
    <PlanPicker onPick={providers => void submit(providers)} onSkip={onSkip} skipLabel={skipLabel} busy={busy} failure={failure} />
  );
}
