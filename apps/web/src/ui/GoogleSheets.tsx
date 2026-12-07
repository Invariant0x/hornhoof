import { useEffect, useId, useState, type FormEvent } from 'react';
import { api } from '../api';
import { errorText, useT } from '../i18n';
import type { GoogleSheetsConfig } from '../types';
import { Field } from './Field';

function GoogleSheetsForm({
  saved,
  credentials,
  shareEmail,
  busy,
  onCredentials,
  onShareEmail,
  onSubmit,
  onCancel,
}: {
  saved: GoogleSheetsConfig | null;
  credentials: string;
  shareEmail: string;
  busy: boolean;
  onCredentials: (v: string) => void;
  onShareEmail: (v: string) => void;
  onSubmit: (e: FormEvent) => void;
  onCancel: () => void;
}) {
  const t = useT();
  const canSave = !busy && Boolean(saved || credentials.trim());
  return (
    <form className="repo-form" onSubmit={onSubmit}>
      <Field label={t.googleSheets.keyLabel} hint={saved ? t.googleSheets.keyKeep : t.googleSheets.keyHint}>
        {p => <textarea {...p} rows={4} value={credentials} onChange={e => onCredentials(e.target.value)} maxLength={32_000} spellCheck={false} />}
      </Field>
      <Field label={t.googleSheets.shareLabel} hint={t.googleSheets.shareHint}>
        {p => <input {...p} type="email" autoComplete="off" value={shareEmail} onChange={e => onShareEmail(e.target.value)} maxLength={254} />}
      </Field>
      <div className="repo-actions">
        <button className="btn small" type="submit" disabled={!canSave}>
          {t.common.save}
        </button>
        <button className="btn small ghost" type="button" onClick={onCancel}>
          {t.common.cancel}
        </button>
      </div>
    </form>
  );
}

function GoogleSheetsConfirmRemove({ busy, onConfirm, onKeep }: { busy: boolean; onConfirm: () => void; onKeep: () => void }) {
  const t = useT();
  return (
    <div className="repo-actions">
      <span>{t.googleSheets.removeAsk}</span>
      <button className="btn small" type="button" disabled={busy} onClick={onConfirm}>
        {t.googleSheets.yesRemove}
      </button>
      <button className="btn small ghost" type="button" onClick={onKeep}>
        {t.googleSheets.keep}
      </button>
    </div>
  );
}

function GoogleSheetsSummary({
  google,
  removing,
  busy,
  onEdit,
  onAskRemove,
  onConfirmRemove,
  onKeep,
}: {
  google: GoogleSheetsConfig | null;
  removing: boolean;
  busy: boolean;
  onEdit: () => void;
  onAskRemove: () => void;
  onConfirmRemove: () => void;
  onKeep: () => void;
}) {
  const t = useT();
  return (
    <div className="repo">
      <p>{google ? t.googleSheets.saved(google.account, google.keyLast4, google.shareEmail) : t.googleSheets.none}</p>
      {removing ? (
        <GoogleSheetsConfirmRemove busy={busy} onConfirm={onConfirmRemove} onKeep={onKeep} />
      ) : google ? (
        <div className="repo-actions">
          <button className="btn small ghost" type="button" onClick={onEdit}>
            {t.googleSheets.change}
          </button>
          <button className="btn small ghost" type="button" onClick={onAskRemove}>
            {t.googleSheets.remove}
          </button>
        </div>
      ) : (
        <div className="repo-actions">
          <button className="btn small ghost" type="button" onClick={onEdit}>
            {t.googleSheets.connect}
          </button>
        </div>
      )}
    </div>
  );
}

function buildPutPayload(credentials: string, shareEmail: string) {
  const trimmed = credentials.trim();
  return { ...(trimmed ? { credentials: trimmed } : {}), shareEmail: shareEmail.trim() || null };
}

export function CompanyGoogleSheets() {
  const t = useT();
  const id = useId();
  const [google, setGoogle] = useState<GoogleSheetsConfig | null | undefined>(undefined);
  const [mode, setMode] = useState<'view' | 'edit' | 'remove'>('view');
  const [credentials, setCredentials] = useState('');
  const [shareEmail, setShareEmail] = useState('');
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);

  useEffect(() => {
    api
      .get<{ google: GoogleSheetsConfig | null }>('/api/google-sheets')
      .then(found => setGoogle(found.google))
      .catch(setFailure);
  }, []);

  if (google === undefined && failure === null) return null;

  async function applyChange(action: () => Promise<GoogleSheetsConfig | null>) {
    setBusy(true);
    setFailure(null);
    try {
      setGoogle(await action());
      setCredentials('');
      setMode('view');
    } catch (err) {
      setFailure(err);
    } finally {
      setBusy(false);
    }
  }

  function openForm() {
    setCredentials('');
    setShareEmail(google?.shareEmail ?? '');
    setFailure(null);
    setMode('edit');
  }

  function submitForm(e: FormEvent) {
    e.preventDefault();
    const payload = buildPutPayload(credentials, shareEmail);
    void applyChange(async () => (await api.put<{ google: GoogleSheetsConfig }>('/api/google-sheets', payload)).google);
  }

  return (
    <section className="settings-part" aria-labelledby={`${id}-title`}>
      <h3 id={`${id}-title`}>{t.googleSheets.title}</h3>
      <p>{t.googleSheets.about}</p>
      <GoogleSheetsBody
        google={google}
        mode={mode}
        credentials={credentials}
        shareEmail={shareEmail}
        busy={busy}
        onCredentials={setCredentials}
        onShareEmail={setShareEmail}
        onSubmit={submitForm}
        onEdit={openForm}
        onMode={setMode}
        onConfirmRemove={() => void applyChange(async () => (await api.del('/api/google-sheets'), null))}
      />
      {failure !== null && (
        <p className="alert" role="alert">
          {errorText(t, failure)}
        </p>
      )}
    </section>
  );
}

function GoogleSheetsBody({
  google,
  mode,
  credentials,
  shareEmail,
  busy,
  onCredentials,
  onShareEmail,
  onSubmit,
  onEdit,
  onMode,
  onConfirmRemove,
}: {
  google: GoogleSheetsConfig | null | undefined;
  mode: 'view' | 'edit' | 'remove';
  credentials: string;
  shareEmail: string;
  busy: boolean;
  onCredentials: (v: string) => void;
  onShareEmail: (v: string) => void;
  onSubmit: (e: FormEvent) => void;
  onEdit: () => void;
  onMode: (m: 'view' | 'edit' | 'remove') => void;
  onConfirmRemove: () => void;
}) {
  if (google === undefined) return null;
  if (mode === 'edit') {
    return (
      <GoogleSheetsForm
        saved={google}
        credentials={credentials}
        shareEmail={shareEmail}
        busy={busy}
        onCredentials={onCredentials}
        onShareEmail={onShareEmail}
        onSubmit={onSubmit}
        onCancel={() => onMode('view')}
      />
    );
  }
  return (
    <GoogleSheetsSummary
      google={google}
      removing={mode === 'remove'}
      busy={busy}
      onEdit={onEdit}
      onAskRemove={() => onMode('remove')}
      onConfirmRemove={onConfirmRemove}
      onKeep={() => onMode('view')}
    />
  );
}
