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

function DepartmentPicker({ departments, selected, onToggle, onClose, allIncluded }: {
  departments: Department[];
  selected: Set<string>;
  onToggle: (id: string) => void;
  onClose: () => void;
  allIncluded: boolean;
}) {
  const t = useT();
  const dialogRef = useRef<HTMLDialogElement>(null);
  const [query, setQuery] = useState('');
  const [page, setPage] = useState(0);
  const PER_PAGE = 8;

  useEffect(() => {
    dialogRef.current?.showModal();
  }, []);

  const filtered = departments.filter(d => d.name.toLowerCase().includes(query.toLowerCase()));
  const totalPages = Math.max(1, Math.ceil(filtered.length / PER_PAGE));
  const safePage = Math.min(page, totalPages - 1);
  const pageItems = filtered.slice(safePage * PER_PAGE, (safePage + 1) * PER_PAGE);

  return (
    <dialog
      ref={dialogRef}
      className="department-picker"
      aria-label={t.map.departments(departments.length)}
      onClose={onClose}
    >
      <h3>{t.map.departments(departments.length)}</h3>
      <input
        type="search"
        placeholder={t.tables.search}
        aria-label={t.tables.search}
        value={query}
        onChange={e => { setQuery(e.target.value); setPage(0); }}
      />
      {filtered.length === 0 ? (
        <p>{t.tables.noMatch}</p>
      ) : (
        <div className="department-options" role="group" aria-label={t.map.departments(departments.length)}>
          {pageItems.map(dept => (
            <label key={dept.id}>
              <input
                type="checkbox"
                value={dept.id}
                checked={allIncluded || selected.has(dept.id)}
                disabled={allIncluded}
                onChange={() => onToggle(dept.id)}
              />
              {dept.name}
            </label>
          ))}
        </div>
      )}
      <p aria-live="polite">{filtered.length === 0 ? '' : `${safePage * PER_PAGE + 1}–${safePage * PER_PAGE + pageItems.length} / ${filtered.length}`}</p>
      <div className="actions">
        <button type="button" className="btn ghost" disabled={safePage === 0} onClick={() => setPage(p => p - 1)}>{t.common.back}</button>
        <button type="button" className="btn ghost" disabled={safePage >= totalPages - 1} onClick={() => setPage(p => p + 1)}>{t.common.next}</button>
        <button type="button" className="btn" onClick={() => dialogRef.current?.close()}>{t.common.done}</button>
      </div>
    </dialog>
  );
}

export default function ConnectionAccess({ id, audience, departments, labels, onSaved }: Props) {
  const t = useT();
  const [mode, setMode] = useState<Audience['mode']>(audience.mode);
  const [selected, setSelected] = useState<Set<string>>(new Set(audience.departments ?? []));
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState(false);
  const [pickerOpen, setPickerOpen] = useState(false);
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

  const showSummary = mode === 'company' || mode === 'departments';

  const summaryText = mode === 'company'
    ? t.map.departments(departments.length)
    : `${t.map.departments(selected.size)} / ${departments.length}`;

  const detail = labels.accessAudience + ' · ' + (mode === 'owner'
    ? labels.accessPrivate
    : mode === 'company'
      ? labels.accessCompany
      : `${selected.size} / ${departments.length}`);

  return (
    <Block title={labels.accessAudience}>
      <div className="connection-access">
        <fieldset disabled={saving} aria-label={labels.accessAudience}>
          <div className="access-modes">
            {MODES.map(m => (
              <label key={m.value}>
                <input type="radio" name={`access-mode-${id}`} value={m.value} checked={mode === m.value} onChange={() => setMode(m.value)} disabled={m.value === 'departments' && departments.length === 0} />
                {labels[m.labelKey]}
              </label>
            ))}
          </div>
        </fieldset>
        <p>{labels.accessUseOnly}</p>
        <div className="access-actions" aria-busy={saving} title={saving ? t.common.saving : undefined}>
          <button
            type="button"
            className="btn ghost department-summary"
            style={{ visibility: showSummary ? 'visible' : 'hidden' }}
            disabled={saving}
            onClick={() => setPickerOpen(true)}
          >
            {summaryText}
          </button>
          <ConfirmAction
            label={t.common.save}
            disabled={!canSave}
            detail={detail}
            onConfirm={() => void save()}
          />
        </div>
        {error && <p role="alert">{t.common.somethingWrong}</p>}
        {pickerOpen && (
          <DepartmentPicker
            departments={departments}
            selected={selected}
            onToggle={toggleDept}
            onClose={() => setPickerOpen(false)}
            allIncluded={mode === 'company'}
          />
        )}
      </div>
    </Block>
  );
}
