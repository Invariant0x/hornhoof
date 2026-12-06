import { useState } from 'react';
import type { ProgramInfo } from '@hornhoof/protocol';
import { api } from '../api';
import { errorText, useT } from '../i18n';
import { Block, Rows, type Row } from './CardBlocks';

const NAMES: Record<ProgramInfo['id'], string> = { claude: 'Claude Code', codex: 'Codex', kimi: 'Kimi Code' };
type Programs = ProgramInfo[] | null | undefined;
type Props = { id: string; online: boolean; programs: Programs; canUpdate: boolean; onUpdated(): Promise<void> };

function ProgramVersion({ program }: { program: ProgramInfo }) {
  const t = useT();
  return <div>{program.version ?? t.machines.programVersionUnknown}
    {program.updating && <small>{t.machines.programUpdating}</small>}
    {program.failed && !program.repair && <small><span className="update-error">{t.machines.programUpdateFailed}</span></small>}
    {program.repair === 'reinstalling' && <small>{t.machines.programReinstalling}</small>}
    {program.repair === 'broken' && <small><span className="update-error">{t.machines.programBroken(program.reason ?? null)}</span></small>}
  </div>;
}

function ProgramRows({ programs }: { programs: ProgramInfo[] }) {
  const rows = Object.entries(NAMES).flatMap<Row>(([id, name]) => {
    const versions = programs.filter(program => program.id === id);
    return versions.length ? [[id, name, <div className="cb-stack">{versions.map(program => <ProgramVersion key={JSON.stringify([program.id, program.version])} program={program} />)}</div>]] : [];
  });
  return <Rows rows={rows} />;
}

function ProgramBody({ online, programs }: { online: boolean; programs: Programs }) {
  const t = useT();
  if (!online) return <p className="cb-note cb-row">{t.machines.programsOffline}</p>;
  if (!programs) return <p className="cb-note cb-row">{t.machines.programsUnknown}</p>;
  if (!programs.length) return <><p className="cb-note cb-row">{t.machines.programsEmpty}</p><p className="cb-note cb-row">{t.machines.programsEmptyHint}</p></>;
  return <ProgramRows programs={programs} />;
}

function useProgramUpdate(id: string, onUpdated: () => Promise<void>) {
  const [pending, setPending] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);
  const update = async () => {
    setPending(true);
    setFailure(null);
    try {
      await api.post(`/api/machines/${encodeURIComponent(id)}/programs/update`);
      await onUpdated();
    } catch (err) {
      setFailure(err);
    } finally {
      setPending(false);
    }
  };
  return { pending, failure, update };
}

const hasPrograms = (online: boolean, programs: Programs) => online && Boolean(programs?.length);
const updating = (programs: Programs) => programs?.some(program => program.updating) ?? false;

/* The Agent programs block of a machine's Settings tab (#2223): a row for each program with its version, and the update
   of them all in the title row. */
export function ProgramVersions({ id, online, programs, canUpdate, onUpdated }: Props) {
  const t = useT();
  const { pending, failure, update } = useProgramUpdate(id, onUpdated);
  const busy = pending || (online && updating(programs));
  const button = canUpdate && <button type="button" className="act" disabled={!hasPrograms(online, programs) || busy} onClick={() => void update()}>{t.machines.updatePrograms}</button>;
  return (
    <Block title={t.machines.programs} actions={button || undefined}>
      <ProgramBody online={online} programs={programs} />
      {busy && <p className="cb-note" role="status">{t.machines.programsUpdating}</p>}
      {failure !== null && <p className="alert" role="alert">{errorText(t, failure)}</p>}
    </Block>
  );
}
