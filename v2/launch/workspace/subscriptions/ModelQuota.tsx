import { useState, useEffect, useRef } from 'react';
import { useT } from '../../../../apps/web/src/i18n';
import { fetchWithDeadline } from '../request';

interface ModelQuotaProps {
  id: string;
  model: { id: string; name: string; efforts?: string[]; defaultEffort?: string };
}

export default function ModelQuota({ id, model }: ModelQuotaProps) {
  const t = useT();
  const [effort, setEffort] = useState('');
  const [status, setStatus] = useState<number | null>(null);
  const controllerRef = useRef<AbortController | null>(null);

  useEffect(() => {
    return () => {
      controllerRef.current?.abort();
    };
  }, []);

  const handleCheck = () => {
    if (status === 0) return;
    controllerRef.current?.abort();
    const ctrl = new AbortController();
    controllerRef.current = ctrl;
    setStatus(0);

    fetchWithDeadline('/api/team/connections/' + encodeURIComponent(id) + '/models/check', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ model: model.id, effort }),
      signal: ctrl.signal,
    })
      .then((res) => {
        if (ctrl.signal.aborted) return;
        setStatus(res.status);
      })
      .catch(() => {
        if (ctrl.signal.aborted) return;
        setStatus(500);
      });
  };

  const handleEffortChange = (value: string) => {
    setEffort(value);
    setStatus(null);
  };

  const loading = status === 0;
  const defaultLabel = model.defaultEffort
    ? t.agent.defaultEffort(t.agent.efforts[model.defaultEffort] ?? model.defaultEffort)
    : t.agent.default;

  let result: string | null = null;
  let resultIsError = false;
  if (status !== null && status !== 0) {
    if (status === 204) {
      result = t.subs.quotaAvailable;
    } else if (status === 409) {
      result = t.subs.quotaUnavailable;
      resultIsError = true;
    } else if (status === 422) {
      result = t.subs.choiceUnavailable;
      resultIsError = true;
    } else {
      result = t.common.somethingWrong;
      resultIsError = true;
    }
  }

  return (
    <div className="model-quota">
      {model.efforts && model.efforts.length > 0 && (
        <label>
          {t.agent.effort}
          <select
            value={effort}
            onChange={(e) => handleEffortChange(e.target.value)}
            disabled={loading}
          >
            <option value="">{defaultLabel}</option>
            {model.efforts.map((level) => (
              <option key={level} value={level}>
                {t.agent.efforts[level] ?? level}
              </option>
            ))}
          </select>
        </label>
      )}
      <button type="button" className="btn ghost" onClick={handleCheck} disabled={loading}>
        {loading ? t.subs.checkingQuota : t.subs.checkQuota}
      </button>
      {result && (
        <span role={resultIsError ? 'alert' : 'status'}>{result}</span>
      )}
    </div>
  );
}
