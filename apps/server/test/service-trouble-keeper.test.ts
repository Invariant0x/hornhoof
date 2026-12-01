import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { beforeEach, describe, expect, it } from 'vitest';
import { company, hasLeader, prepareCompany, worker } from './worker-keeper-fixture.js';
import { controlledTime, until } from './worker-keeper-time.js';

/* The updater of a machine writes the services it had to start again into services.json of the folder it shares with
   the keeper, and the keeper tells the company with its report. Made-up services. */
beforeEach(controlledTime);
await prepareCompany();

const TROUBLE = { service: 'keeper', since: 1_795_000_000, state: 'down', exit: 0, restarts: 1, gaveUp: null, recovered: null, until: null };

describe('the keeper, for what its updater had to start again', { timeout: 60_000 }, () => {
  it('tells the company with its report, on the server machine and on a worker', async () => {
    const heard: { via: string; services: unknown }[] = [];
    const c = await company({}, {}, {}, ({ method, url, via, body }) => {
      if (method === 'POST' && url === '/api/network/report' && body && typeof body === 'object' && 'services' in body) heard.push({ via, services: body.services });
      return null;
    }, true);
    const w = await worker(c);
    await until(() => hasLeader(w.status()) && c.keeper['identity']!.certificate() !== null);
    writeFileSync(join(c.control, 'services.json'), JSON.stringify({ incidents: [TROUBLE] }));
    writeFileSync(join(w.config.controlDir, 'services.json'), JSON.stringify({ incidents: [{ ...TROUBLE, service: 'front' }] }));
    await w.keeper['report']();
    await c.keeper['identity']!['report']();
    expect(heard).toContainEqual({ via: 'keeper', services: [TROUBLE] });
    expect(heard.filter(report => report.via !== 'keeper')).toContainEqual(expect.objectContaining({ services: [{ ...TROUBLE, service: 'front' }] }));

    /* A file it cannot read says nothing, and the report goes on. */
    writeFileSync(join(w.config.controlDir, 'services.json'), 'not a report');
    heard.length = 0;
    await w.keeper['report']();
    expect(heard.filter(report => report.via !== 'keeper')).toEqual([]);
    expect(w.lines.filter(line => line.includes('Could not report'))).toEqual([]);
  });
});
