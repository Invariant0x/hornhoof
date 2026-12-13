import { useState, useEffect, useRef } from 'react';
import { Block } from '../../../../apps/web/src/ui/CardBlocks';
import { fetchWithDeadline } from '../request';
import { useT } from '../../../../apps/web/src/i18n';
import { ConfirmAction } from './ConfirmAction';

export type Audience = { mode: 'owner' | 'departments' | 'company'; departments?: string[] };
export type Department = { id: string; name: string };

interface Props {
  id: string;
  audience: Audience;
  departments: Department[];
  labels: Record<string, string>;
  onSaved: () => void;
}

const MODES: { value: Audience['mode']; labelKey: string }[] = [
  { value: 'owner', labelKey: 'accessPrivate' },
  { value: 'departments', labelKey: 'accessDepartments' },
  { value: 'company', labelKey: 'accessCompany' },
];

export default function ConnectionAccess({ id, audience, departments, labels, onSaved }: Props) {
  const t = useT();
  const [mode, setMode] = useState<Audience['mode']>(audience.mode);
  const [selected, setSelected] = useState<Set<string>>(new Set(audience.departments ?? []));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState(false);
  const abortRef = useRef<AbortController | null>(null);

  useEffect(() => () => { abortRef.current?.abort(); }, []);

  useEffect(() => {
    setMode(audience.mode);
    setSelected(new Set(audience.departments ?? []));
    setError(false);
    setSaving(false);
    abortRef.current = null;
  }, [audience]);

  const dirty = mode !== audience.mode ||
    (mode === 'departments' && (
      audience.departments === undefined ||
      selected.size !== audience.departments.length ||
      [...selected].some(d => !audience.departments?.includes(d))
    ));

  const canSave = dirty && !saving && (mode !== 'departments' || selected.size > 0);

  const save = async () => {
    if (!canSave || abortRef.current) return;
    const controller = new AbortController();
    abortRef.current = controller;
    setSaving(true);
    setError(false);
    const body: { mode: string; departments?: string[] } = { mode };
    if (mode === 'departments') body.departments = [...selected];
    try {
      const res = await fetchWithDeadline(
        `/api/team/connections/${encodeURIComponent(id)}/access`,
        { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body), signal: controller.signal },
      );
      if (controller.signal.aborted) return;
      if (res.status === 204) { onSaved(); return; }
      throw new Error(`unexpected status ${res.status}`);
    } catch {
      if (controller.signal.aborted) return;
      abortRef.current = null;
      setSaving(false);
      setError(true);
    }
  };

  const toggleDept = (deptId: string) => {
    setSelected(prev => {
      const next = new Set(prev);
      if (next.has(deptId)) next.delete(deptId); else next.add(deptId);
      return next;
    });
  };

  return (
    <Block title={labels.accessAudience}>
      <div className="connection-access">
        <p>{labels.accessUseOnly}</p>
        <fieldset disabled={saving} aria-label={labels.accessAudience}>
          {MODES.map(m => (
            <label key={m.value}>
              <input type="radio" name={`access-mode-${id}`} value={m.value} checked={mode === m.value} onChange={() => setMode(m.value)} disabled={m.value === 'departments' && departments.length === 0} />
              {labels[m.labelKey]}
            </label>
          ))}
          {departments.length > 0 && (
            <div className="department-options" role="group" aria-label={labels.accessDepartments}>
              {departments.map(dept => (
                <label key={dept.id}>
                  <input type="checkbox" value={dept.id} disabled={mode !== 'departments'} checked={mode === 'departments' && selected.has(dept.id)} onChange={() => toggleDept(dept.id)} />
                  {dept.name}
                </label>
              ))}
            </div>
          )}
        </fieldset>
        {error && <p role="alert">{t.common.somethingWrong}</p>}
        <ConfirmAction
          label={saving ? t.common.saving : t.common.save}
          disabled={!canSave}
          detail={labels.accessAudience + ' · ' + (mode === 'owner' ? labels.accessPrivate : mode === 'company' ? labels.accessCompany : departments.filter(d => selected.has(d.id)).map(d => d.name).join(', '))}
          onConfirm={() => void save()}
        />
      </div>
    </Block>
  );
}
