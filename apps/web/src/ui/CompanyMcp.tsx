import { useEffect, useState } from 'react';
import { api, ApiFailure } from '../api';
import { errorText, useT } from '../i18n';
import { Field } from './Field';
import { IntegrationCard } from './IntegrationCard';

const path = '/api/company/mcp-servers';
type Operation = { name: string; description?: string };
type Mode = 'read' | 'change';
type Staff = { id: string; name: string };
type Saved = { name: string; url: string; revision: string; agentIds: string[]; operations: Record<string, Mode> };
type View = { servers: Saved[]; agents: Staff[] };

function Editor({ saved, staff, close, refresh }: { saved?: Saved; staff: Staff[]; close: () => void; refresh: () => Promise<void> }) {
  const t = useT(),
    words = t.mcpServers;
  const [name, setName] = useState(saved?.name ?? ''),
    [url, setUrl] = useState(saved?.url ?? ''),
    [bearer, setBearer] = useState('');
  const [agents, setAgents] = useState(saved?.agentIds.filter((id) => staff.some((a) => a.id === id)) ?? []);
  const [modes, setModes] = useState<Record<string, Mode>>(saved?.operations ?? {});
  const [tools, setTools] = useState<Operation[] | null>(null),
    [filter, setFilter] = useState(''),
    [offset, setOffset] = useState(0);
  const [busy, setBusy] = useState(false),
    [error, setError] = useState('');
  const connection = { url: url.trim(), ...(bearer ? { bearer } : {}) };
  const update = async () => {
    setBusy(true);
    setError('');
    try {
      if (tools === null) {
        const preview = await api.post<{ tools: Operation[] }>(path + '/preview', { name, ...connection });
        const found = new Set(preview.tools.map((tool) => tool.name));
        setModes((old) => Object.fromEntries(Object.entries(old).filter(([key]) => found.has(key))));
        setTools(preview.tools);
        setOffset(0);
      } else {
        await api.put(path + '/' + name, { ...connection, revision: saved?.revision, agentIds: agents, operations: modes });
        setBearer('');
        await refresh();
        close();
      }
    } catch (e) {
      setError(errorText(t, e));
    } finally {
      setBusy(false);
    }
  };
  const matching = (tools ?? []).filter((tool) => (tool.name + ' ' + (tool.description ?? '')).toLowerCase().includes(filter.toLowerCase()));
  return (
    <form
      className="repo-form mcp-editor"
      aria-busy={busy}
      autoComplete="off"
      onSubmit={(e) => {
        e.preventDefault();
        void update();
      }}
    >
      <Field label={words.name} hint={words.nameHint}>
        {(props) => (
          <input
            {...props}
            value={name}
            required
            pattern="[a-z][a-z0-9\-]{0,31}"
            maxLength={32}
            disabled={busy || Boolean(saved)}
            onChange={(e) => {
              setName(e.target.value);
              setTools(null);
            }}
          />
        )}
      </Field>
      <Field label={words.url}>
        {(props) => (
          <input
            {...props}
            type="url"
            required
            value={url}
            disabled={busy}
            onChange={(e) => {
              setUrl(e.target.value);
              setBearer('');
              setModes({});
              setTools(null);
            }}
          />
        )}
      </Field>
      <Field label={words.token} hint={words.tokenHint}>
        {(props) => (
          <input
            {...props}
            type="password"
            autoComplete="new-password"
            value={bearer}
            disabled={busy}
            onChange={(e) => {
              setBearer(e.target.value);
              setTools(null);
            }}
          />
        )}
      </Field>
      {tools !== null && (
        <>
          <fieldset className="field-group" disabled={busy}>
            <legend>{words.agents}</legend>
            <div className="field-group-body">
              {staff.map((a) => (
                <label className="check-card" key={a.id}>
                  <input
                    type="checkbox"
                    checked={agents.includes(a.id)}
                    onChange={(e) => setAgents(e.target.checked ? [...agents, a.id] : agents.filter((id) => id !== a.id))}
                  />
                  <span>{a.name}</span>
                </label>
              ))}
            </div>
          </fieldset>
          <fieldset className="field-group" disabled={busy}>
            <legend>{words.operations}</legend>
            <div className="field-group-body">
              <Field label={words.filter}>
                {(props) => (
                  <input
                    {...props}
                    type="search"
                    value={filter}
                    onChange={(e) => {
                      setFilter(e.target.value);
                      setOffset(0);
                    }}
                  />
                )}
              </Field>
              {matching.slice(offset, offset + 12).map((tool) => (
                <Field key={tool.name} label={tool.name} hint={tool.description}>
                  {(props) => (
                    <select
                      {...props}
                      value={Object.hasOwn(modes, tool.name) ? modes[tool.name] : ''}
                      onChange={(e) => {
                        const value = e.target.value as Mode | '';
                        const next = { ...modes, [tool.name]: value || ('read' as Mode) };
                        if (!value) delete next[tool.name];
                        setModes(next);
                      }}
                    >
                      <option value="">{words.off}</option>
                      <option value="read">{words.read}</option>
                      <option value="change">{words.change}</option>
                    </select>
                  )}
                </Field>
              ))}
              {!matching.length && <p className="muted">{tools.length ? words.noMatch : words.empty}</p>}
              {matching.length > 12 && (
                <div className="repo-actions">
                  <button type="button" className="btn small ghost" disabled={offset === 0} onClick={() => setOffset(offset - 12)}>
                    {words.previous}
                  </button>
                  <button type="button" className="btn small ghost" disabled={offset + 12 >= matching.length} onClick={() => setOffset(offset + 12)}>
                    {words.next}
                  </button>
                </div>
              )}
            </div>
          </fieldset>
        </>
      )}
      {error && (
        <p role="alert" className="alert">
          {error}
        </p>
      )}
      <div className="repo-actions">
        <button className="btn small" disabled={busy || (tools !== null && (!agents.length || !Object.keys(modes).length))}>
          {busy ? t.common.loading : tools === null ? words.find : words.save}
        </button>
        <button type="button" className="btn small ghost" disabled={busy} onClick={close}>
          {words.cancel}
        </button>
      </div>
    </form>
  );
}

export function CompanyMcpCard() {
  const t = useT(),
    words = t.mcpServers;
  const [view, setView] = useState<View | null>(null),
    [edit, setEdit] = useState<string | null>(null),
    [remove, setRemove] = useState<string | null>(null),
    [error, setError] = useState(''),
    [busy, setBusy] = useState(false);
  const load = async () => {
    setView(await api.get<View>(path));
  };
  useEffect(() => {
    void load().catch((e) => setError(errorText(t, e)));
  }, [t]);
  async function disconnect(connection: Saved) {
    setBusy(true);
    setError('');
    try {
      await api.del(path + '/' + connection.name + '?revision=' + encodeURIComponent(connection.revision));
      setRemove(null);
      await load();
    } catch (e) {
      setError(errorText(t, e));
      if (e instanceof ApiFailure && e.status === 409) {
        setRemove(null);
        await load().catch((next) => setError(errorText(t, next)));
      }
    } finally {
      setBusy(false);
    }
  }
  return (
    <IntegrationCard name={words.title} about={words.about} connected={Boolean(view?.servers.length)}>
      {error && (
        <p className="alert" role="alert">
          {error}
        </p>
      )}
      {!view && !error && <p role="status">{t.common.loading}</p>}
      {view &&
        (edit === null ? (
          <>
            {view.servers.map((s) => (
              <div className="repo mcp-connection" key={s.name}>
                <strong>{s.name}</strong>
                <p>{s.url}</p>
                <div className="repo-actions">
                  {remove === s.name ? (
                    <>
                      <button type="button" className="btn small danger" disabled={busy} onClick={() => void disconnect(s)}>
                        {words.confirm}
                      </button>
                      <button type="button" className="btn small ghost" disabled={busy} onClick={() => setRemove(null)}>
                        {words.cancel}
                      </button>
                    </>
                  ) : (
                    <>
                      <button className="btn small ghost" onClick={() => setEdit(s.name)}>
                        {words.edit}
                      </button>
                      <button className="btn small ghost danger" onClick={() => setRemove(s.name)}>
                        {words.remove}
                      </button>
                    </>
                  )}
                </div>
              </div>
            ))}
            <button className="btn small" onClick={() => setEdit('')}>
              {words.connect}
            </button>
          </>
        ) : (
          <Editor key={edit} saved={view.servers.find((s) => s.name === edit)} staff={view.agents} close={() => setEdit(null)} refresh={load} />
        ))}
    </IntegrationCard>
  );
}
