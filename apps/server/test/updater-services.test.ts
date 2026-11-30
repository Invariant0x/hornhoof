import { existsSync, lstatSync, mkdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { beforeAll, describe, expect, it } from 'vitest';
import { until } from './helpers-basic.js';
import { JQ, runUpdaterStep, stand, startLoop, type Stand } from './updater-fixture.js';

/* A service of the install that was stopped through Docker stays stopped, whatever its restart policy: a command on a
   computer once stopped its keeper, which ended with code 0 and stood for six days, and the machine said nothing. The
   updater starts such a service again, backs off when restarts do not hold, and tells the company. What it stops
   itself, in an update, a restore or a wipe, stays stopped, and so does what is written down as stopped until a time.
   Made-up project and containers. */
const NOW = 1_795_000_000;
const BUILD = `ghcr.io/invariant0x/hornhoof@sha256:${'a'.repeat(64)}`;
const OLD_BUILD = `ghcr.io/invariant0x/hornhoof@sha256:${'b'.repeat(64)}`;
const ENV = `COMPOSE_PROJECT_NAME=acme-team\nHORNHOOF_ROLE=data\nHORNHOOF_APP_REF=${BUILD}\n`;

type Container = { service: string; id?: string; status?: string; exit?: number; health?: string; policy?: string; image?: string };
const containers = (list: Container[]) => list
  .map(c => [c.id ?? `${c.service}1`, c.service, c.status ?? 'running', c.exit ?? 0, c.health ?? '', c.policy ?? 'unless-stopped', c.image ?? BUILD].join('|'))
  .join(' ');
const stopped = (service: string, more: Partial<Container> = {}): Container => ({ service, status: 'exited', ...more });
const unhealthy = (service: string): Container => ({ service, health: 'unhealthy' });
const running = (service: string): Container => ({ service });

const look = (s: Stand, after: number, list: Container[], env: Record<string, string> = {}) =>
  runUpdaterStep(s, 'watch_services', { STUB_COMPUTER_NOW: String(NOW + after), STUB_SERVICE_CONTAINERS: containers(list), ...env });
/* Looks at each of these moments, and what all of them said. */
async function looks(s: Stand, moments: number[], list: Container[], env: Record<string, string> = {}): Promise<string> {
  let said = '';
  for (const after of moments) {
    const r = await look(s, after, list, env);
    expect(r.code, r.out).toBe(0);
    said += r.out;
  }
  return said;
}
const calls = (s: Stand) => readFileSync(s.log, 'utf8').split('\n').filter(Boolean);
const starts = (s: Stand) => calls(s).filter(c => /^docker (start|restart) /.test(c));
type Incident = { service: string; since: number; state: string; exit: number | null; restarts: number; gaveUp: number | null; recovered: number | null; until: number | null };
const reportFile = (s: Stand) => join(s.control, 'services.json');
const told = (s: Stand): Incident[] => (existsSync(reportFile(s)) ? (JSON.parse(readFileSync(reportFile(s), 'utf8')) as { incidents: Incident[] }).incidents : []);
const count = (text: string, line: string) => text.split(line).length - 1;

describe('the updater, for a service of the install that stopped or hangs', () => {
  beforeAll(() => {
    if (!JQ) throw new Error('The updater tests need jq. Install it (brew install jq on a Mac, apt install jq on Debian or Ubuntu), then run them again.');
  });

  /* docker stop by hand, outside the updater: the container ends with code 0, and Docker leaves it stopped. */
  it('starts again a service stopped by hand with docker stop, two minutes on, says so and tells the company', async () => {
    const s = stand(ENV);
    expect(await looks(s, [-60], [running('keeper'), running('front')])).toBe('');
    const down = [stopped('keeper', { exit: 0, policy: 'unless-stopped' }), running('front')];
    const early = await looks(s, [0, 119], down);
    expect(starts(s)).toEqual([]);
    expect(early).toBe('');
    expect(told(s)).toEqual([]);

    const said = await looks(s, [120], down);
    expect(starts(s)).toEqual(['docker start keeper1']);
    expect(said).toContain('keeper stopped with code 0. Starting it again (restart 1 of 3).');
    expect(told(s)).toEqual([{ service: 'keeper', since: NOW, state: 'down', exit: 0, restarts: 1, gaveUp: null, recovered: null, until: null }]);

    /* Ten minutes of running well end it, and the company hears that too, for a day. */
    const up = [running('keeper'), running('front')];
    expect(await looks(s, [150, 749], up)).toBe('');
    expect(await looks(s, [750], up)).toContain('keeper runs again.');
    expect(told(s)).toEqual([{ service: 'keeper', since: NOW, state: 'down', exit: 0, restarts: 1, gaveUp: null, recovered: NOW + 750, until: null }]);
    await looks(s, [750 + 86_399], up);
    expect(told(s)).toHaveLength(1);
    await looks(s, [750 + 86_400], up);
    expect(told(s)).toEqual([]);
  });

  /* A keeper at a long download writes its word to the app no more for hours, and a restart would start the download
     over: only what Docker itself says of a container counts. */
  it('leaves a keeper that runs alone, however old its last word to the app', async () => {
    const s = stand(ENV);
    writeFileSync(join(s.control, 'keeper.json'), JSON.stringify({ mode: 'off', at: new Date((NOW - 86_400) * 1000).toISOString(), link: null }));
    expect(await looks(s, [0, 600, 7200, 90_000], [running('keeper'), running('front')])).toBe('');
    expect(starts(s)).toEqual([]);
    expect(told(s)).toEqual([]);
  });

  it('says nothing of a service that comes back by itself before its time', async () => {
    const s = stand(ENV);
    const said = await looks(s, [0], [stopped('front', { exit: 1 })]);
    const later = await looks(s, [60, 700], [running('front')]);
    await looks(s, [800], [stopped('front', { exit: 1 })]);
    expect(said + later).toBe('');
    expect(starts(s)).toEqual([]);
    expect(told(s)).toEqual([]);
  });

  it('backs off after three restarts that did not hold, says so once, and then tries once an hour', async () => {
    const s = stand(ENV);
    const down = [stopped('node', { exit: 137 })];
    const tried = await looks(s, [0, 120, 240, 360], down);
    expect(starts(s)).toEqual(['docker start node1', 'docker start node1', 'docker start node1']);
    expect(tried).toContain('node stopped with code 137. Starting it again (restart 3 of 3).');
    expect(tried).not.toContain('did not stay up');

    const gaveUp = await looks(s, [480, 600, 3959], down);
    expect(starts(s)).toHaveLength(3);
    expect(count(gaveUp, 'node did not stay up after 3 restarts. The updater now tries it once an hour.')).toBe(1);
    expect(told(s)).toEqual([{ service: 'node', since: NOW, state: 'down', exit: 137, restarts: 3, gaveUp: NOW + 480, recovered: null, until: null }]);

    const hourly = await looks(s, [3960, 4080, 7559], down);
    expect(starts(s)).toHaveLength(4);
    expect(hourly).toContain('node stopped with code 137. Starting it again (once an hour now).');
    expect(hourly).not.toContain('did not stay up');
    await looks(s, [7560], down);
    expect(starts(s)).toHaveLength(5);
    expect(told(s)[0]).toMatchObject({ restarts: 5, gaveUp: NOW + 480 });
  });

  it('counts a fall soon after a restart as the same trouble, and one after ten good minutes as a new one', async () => {
    const s = stand(ENV);
    await looks(s, [0, 120], [stopped('keeper')]);
    await looks(s, [150], [running('keeper')]);
    const again = await looks(s, [200, 320], [stopped('keeper')]);
    expect(again).toContain('(restart 2 of 3)');
    await looks(s, [330, 930], [running('keeper')]);
    const anew = await looks(s, [1000, 1120], [stopped('keeper')]);
    expect(anew).toContain('(restart 1 of 3)');
    expect(told(s).map(i => [i.since, i.restarts, i.recovered])).toEqual([[NOW, 2, NOW + 930], [NOW + 1000, 1, null]]);
  });

  it('restarts a service that stays unhealthy for five minutes, and one that keeps restarting', async () => {
    const s = stand(ENV);
    await looks(s, [0, 200], [unhealthy('app')]);
    await looks(s, [210], [{ service: 'app', health: 'healthy' }]);
    await looks(s, [250, 549], [unhealthy('app')]);
    expect(starts(s)).toEqual([]);
    const said = await looks(s, [550], [unhealthy('app')]);
    expect(starts(s)).toEqual(['docker restart app1']);
    expect(said).toContain('app is unhealthy. Restarting it (restart 1 of 3).');
    /* While it comes up its health says neither. */
    await looks(s, [560, 2000], [{ service: 'app', health: 'starting' }]);
    expect(starts(s)).toHaveLength(1);

    const other = stand(ENV);
    const looping = await looks(other, [0, 299, 300], [{ service: 'front', status: 'restarting', exit: 1 }]);
    expect(starts(other)).toEqual(['docker restart front1']);
    expect(looping).toContain('front keeps restarting. Restarting it (restart 1 of 3).');
  });

  it('gives a database half an hour before it restarts it, since one that recovers answers nothing meanwhile', async () => {
    const s = stand(ENV);
    await looks(s, [0, 300, 1799], [unhealthy('db')]);
    expect(starts(s)).toEqual([]);
    await looks(s, [1800], [unhealthy('db')]);
    expect(starts(s)).toEqual(['docker restart db1']);
  });

  /* Docker starts again a database that fails by itself: one that stands stopped was stopped by someone, maybe to copy
     its files, and a database started on files half copied is broken. */
  it('never starts a database that stands stopped, says so once and tells the company', async () => {
    const s = stand(ENV);
    const said = await looks(s, [0, 120, 600, 7200], [stopped('db', { exit: 0 })]);
    expect(starts(s)).toEqual([]);
    expect(count(said, 'db stopped with code 0. The updater does not start the database: whoever stopped it may work on its files, and starts it.')).toBe(1);
    expect(told(s).find(i => i.service === 'db')).toEqual({ service: 'db', since: NOW, state: 'down', exit: 0, restarts: 0, gaveUp: null, recovered: null, until: null });
  });

  /* The keeper holds the app off on purpose, as while a machine owes the company what it held: its health fails all
     that time, and a restart would change nothing. */
  it('does not take an app the keeper turned off for a sick one, and still starts one that stopped', async () => {
    const s = stand(ENV);
    const word = (mode: string, at = s) => writeFileSync(join(at.control, 'keeper.json'), JSON.stringify({ mode, at: new Date(NOW * 1000).toISOString(), link: null }));
    word('lead');
    await looks(s, [0], [unhealthy('app')]);
    word('off');
    await looks(s, [60, 3600], [unhealthy('app')]);
    expect(starts(s)).toEqual([]);
    expect(told(s)).toEqual([]);
    /* Led again, its five minutes count afresh. */
    word('lead');
    await looks(s, [3700, 3999], [unhealthy('app')]);
    expect(starts(s)).toEqual([]);
    await looks(s, [4000], [unhealthy('app')]);
    expect(starts(s)).toEqual(['docker restart app1']);
    const left = stand(ENV);
    word('off', left);
    await looks(left, [0, 120], [stopped('app')]);
    expect(starts(left)).toEqual(['docker start app1']);
  });

  it('leaves one-off containers, itself, paused ones and those never started alone', async () => {
    const s = stand(ENV);
    const list = [
      stopped('migrate', { policy: 'no' }),
      stopped('updater'),
      { service: 'front', status: 'paused' },
      /* A compose run cut short in the middle of making a container again: start_unstarted starts the new one. */
      { service: 'node', id: 'node2', status: 'created' },
      stopped('node'),
      /* A container left from before beside the one that runs. */
      running('keeper'),
      stopped('keeper', { id: 'keeper0' }),
    ];
    expect(await looks(s, [0, 600, 7200], list)).toBe('');
    expect(starts(s)).toEqual([]);
    expect(told(s)).toEqual([]);
  });

  it('asks Docker for the containers of its own project, and none made for one command', async () => {
    const s = stand(ENV);
    await looks(s, [0], [running('keeper')]);
    expect(calls(s)[0]).toBe('docker ps -a --filter label=com.docker.compose.project=acme-team --filter label=com.docker.compose.oneoff=False --format {{.ID}}');
    expect(calls(s)).toHaveLength(2);
  });

  it('looks every half minute, not at every pass', async () => {
    const s = stand(ENV);
    const r = await runUpdaterStep(s, 'watch_services; watch_services; watch_services', { STUB_COMPUTER_NOW: String(NOW), STUB_SERVICE_CONTAINERS: containers([running('keeper')]) });
    expect(r.code, r.out).toBe(0);
    expect(calls(s).filter(c => c.startsWith('docker ps'))).toHaveLength(1);
  });

  const BUSY: [string, (s: Stand) => () => void][] = [
    ...['backup', 'install', 'health', 'rollback'].map((step): [string, (s: Stand) => () => void] => [`an update at ${step}`, s => {
      writeFileSync(join(s.control, 'status.json'), JSON.stringify({ id: 'u1', state: 'running', step }));
      return () => writeFileSync(join(s.control, 'status.json'), JSON.stringify({ id: 'u1', state: 'done', step: 'finished' }));
    }]),
    ['the machine taking the data on', s => {
      writeFileSync(join(s.server, '.env.before-data'), ENV);
      return () => rmSync(join(s.server, '.env.before-data'));
    }],
  ];

  it.each(BUSY)('starts nothing during %s, and counts afresh after it', async (_what, begin) => {
    const s = stand(ENV);
    const down = [stopped('keeper'), stopped('app')];
    await looks(s, [0], down);
    const end = begin(s);
    await looks(s, [60, 600], down);
    expect(starts(s)).toEqual([]);
    end();
    await looks(s, [610, 729], down);
    expect(starts(s)).toEqual([]);
    await looks(s, [730], down);
    expect(starts(s).sort()).toEqual(['docker start app1', 'docker start keeper1']);
  });

  /* The command that stopped a keeper went through that keeper, so nothing could take it back. The app and the database
     may be what a running command works on: the app waits for its end, and a database that stands stopped stays so. */
  it('starts a keeper a command on the computer stopped, even while it runs; the app waits for its end', async () => {
    const s = stand(ENV);
    const mark = join(s.computerControl, 'computer', 'c1.started');
    mkdirSync(join(s.computerControl, 'computer'), { recursive: true });
    writeFileSync(mark, '');
    const down = [stopped('keeper'), stopped('front'), stopped('node'), stopped('app'), stopped('db')];
    await looks(s, [0, 120], down);
    expect(starts(s).sort()).toEqual(['docker start front1', 'docker start keeper1', 'docker start node1']);
    rmSync(mark);
    writeFileSync(s.log, '');
    await looks(s, [150, 269], [stopped('app'), stopped('db')]);
    expect(starts(s)).toEqual([]);
    await looks(s, [270], [stopped('app'), stopped('db')]);
    expect(starts(s)).toEqual(['docker start app1']);
  });

  const writeDown = (s: Stand, ...lines: string[]) => writeFileSync(join(s.server, 'stopped-services'), `${lines.join('\n')}\n`);

  it('leaves a service written down as stopped until its time, and tells the company until when', async () => {
    const s = stand(ENV);
    writeDown(s, `app ${NOW + 3600}`);
    const down = [stopped('app'), running('keeper')];
    const said = await looks(s, [0, 120, 3599], down);
    expect(starts(s)).toEqual([]);
    expect(count(said, `app is left as it is until ${new Date((NOW + 3600) * 1000).toISOString().replace('.000', '')}, as stopped-services says.`)).toBe(1);
    expect(told(s)).toEqual([{ service: 'app', since: NOW, state: 'held', exit: null, restarts: 0, gaveUp: null, recovered: null, until: NOW + 3600 }]);

    /* Its time over, it is started again the usual way, two minutes on. */
    expect(await looks(s, [3600, 3719], down)).toBe('');
    expect(starts(s)).toEqual([]);
    await looks(s, [3720], down);
    expect(starts(s)).toEqual(['docker start app1']);
    expect(told(s)).toEqual([{ service: 'app', since: NOW, state: 'down', exit: 0, restarts: 1, gaveUp: null, recovered: null, until: null }]);
  });

  it('says a new time written for a service, and nothing of one that runs', async () => {
    const s = stand(ENV);
    writeDown(s, `app ${NOW + 600}`, `keeper ${NOW + 600}`);
    await looks(s, [0], [stopped('app'), running('keeper')]);
    writeDown(s, `app ${NOW + 7200}`, `keeper ${NOW + 600}`);
    const said = await looks(s, [30, 60], [stopped('app'), running('keeper')]);
    expect(count(said, 'app is left as it is until')).toBe(1);
    expect(said).not.toContain('keeper');
    expect(told(s).map(i => [i.service, i.until])).toEqual([['app', NOW + 7200]]);
    /* Started by hand, its trouble ends as any other. */
    await looks(s, [90, 690], [running('app'), running('keeper')]);
    expect(told(s)).toMatchObject([{ service: 'app', state: 'held', recovered: NOW + 690 }]);
  });

  it('holds nothing by a time over a week ahead, a time gone or a line it cannot read, and says the lines once', async () => {
    const s = stand(ENV);
    writeDown(s, `front ${NOW + 604_801}`, 'node soon', `keeper ${NOW - 10}`, `db ${NOW + 604_800}`);
    const down = [stopped('front'), stopped('node'), stopped('keeper'), stopped('db')];
    const said = await looks(s, [0, 120, 150], down);
    expect(starts(s).sort()).toEqual(['docker start front1', 'docker start keeper1', 'docker start node1']);
    for (const line of [`front ${NOW + 604_801}`, 'node soon']) {
      expect(count(said, `stopped-services line "${line}" holds nothing: write a service and a time in seconds since 1970, a week ahead at most.`), line).toBe(1);
    }
    expect(said).not.toContain(`line "keeper`);
    expect(told(s).find(i => i.service === 'db')).toMatchObject({ state: 'held', until: NOW + 604_800 });
  });

  /* A file written in an editor: a line that ends as on Windows, words apart by two spaces or a tab, a space left at
     the end. */
  it('reads a line of stopped-services whatever spaces, tabs or line ends a person wrote it with', async () => {
    const s = stand(ENV);
    writeDown(s, `app ${NOW + 3600}\r`, `keeper  ${NOW + 3600} `, `front\t${NOW + 3600}`, '  \r');
    const said = await looks(s, [0, 120, 150], [stopped('app'), stopped('keeper'), stopped('front')]);
    expect(starts(s)).toEqual([]);
    expect(said).not.toContain('holds nothing');
    expect(told(s).map(i => [i.service, i.state, i.until])).toEqual([['app', 'held', NOW + 3600], ['front', 'held', NOW + 3600], ['keeper', 'held', NOW + 3600]]);
  });

  it('keeps the app and the node stopped while a restore swaps the database, and looks after the rest', async () => {
    for (const restore of ['status', 'journal'] as const) {
      const s = stand(ENV);
      if (restore === 'status') writeFileSync(join(s.control, 'restore-status.json'), JSON.stringify({ id: 'r1', state: 'running', step: 'swap' }));
      else writeFileSync(join(s.control, 'restore-journal.json'), '{}');
      await looks(s, [0, 120], [stopped('app'), stopped('node'), stopped('keeper')]);
      expect(starts(s), restore).toEqual(['docker start keeper1']);
    }
    const over = stand(ENV);
    writeFileSync(join(over.control, 'restore-status.json'), JSON.stringify({ id: 'r1', state: 'done', step: 'start' }));
    await looks(over, [0, 120], [stopped('node')]);
    expect(starts(over)).toEqual(['docker start node1']);
  });

  it('looks after the build that runs while an update only downloads or waits for its turn', async () => {
    for (const step of ['pull', 'promise', 'wait']) {
      const s = stand(ENV);
      writeFileSync(join(s.control, 'status.json'), JSON.stringify({ id: 'u1', state: 'running', step }));
      await looks(s, [0, 120], [stopped('keeper')]);
      expect(starts(s), step).toEqual(['docker start keeper1']);
    }
  });

  /* A worker waits up to a day for its turn, which only its keeper can pass on: a keeper that stopped meanwhile would
     hold the update, and the machine, until the day ran out. */
  it('looks after the services while a worker waits for its turn', async () => {
    const s = stand('COMPOSE_PROJECT_NAME=acme-team\nHORNHOOF_ROLE=worker\n');
    await looks(s, [-120], [stopped('keeper')]);
    writeFileSync(join(s.control, 'request.json'), JSON.stringify({ id: 'u1' }));
    const word = JSON.stringify({ id: 'u1', commit: '0.4.1', until: NOW + 100 });
    const r = await runUpdaterStep(s, 'ID=u1 TAG=0.4.1; wait_turn', {
      STUB_COMPUTER_NOW: String(NOW),
      STUB_SERVICE_CONTAINERS: containers([stopped('keeper')]),
      STUB_DURING_SLEEP: `printf '%s' '${word}' > '${join(s.control, 'go.json')}'`,
    });
    expect(r.code, r.out).toBe(0);
    expect(starts(s)).toEqual(['docker start keeper1']);
  });

  it('keeps the app stopped when the settings name another build than its container, and says so once', async () => {
    const s = stand(ENV);
    const said = await looks(s, [0, 120, 600, 7200], [stopped('app', { image: OLD_BUILD }), stopped('keeper', { image: OLD_BUILD })]);
    expect(starts(s).filter(c => c.includes('app1'))).toEqual([]);
    expect(starts(s)).toContain('docker start keeper1');
    expect(count(said, 'app is stopped and not of the build the settings name, so only an update or an install starts it.')).toBe(1);
    expect(told(s).find(i => i.service === 'app')).toEqual({ service: 'app', since: NOW, state: 'stale', exit: null, restarts: 0, gaveUp: null, recovered: null, until: null });

    /* On the machine whose database the company writes, an app made and never started waits for an update too. */
    const unstarted = stand(ENV);
    const made = await looks(unstarted, [0, 600], [{ service: 'app', status: 'created' }]);
    expect(starts(unstarted)).toEqual([]);
    expect(made).toContain('app was made and never started, so only an update or an install starts it.');
  });

  it('leaves the app and the database alone while migrations run', async () => {
    const s = stand(ENV);
    await looks(s, [0, 600], [{ service: 'migrate', policy: 'no' }, stopped('app'), stopped('db'), stopped('front')]);
    expect(starts(s)).toEqual(['docker start front1']);
  });

  /* An update that could not put the database back leaves the app stopped for a person: it must not write into a
     database in an unknown state. */
  it.each([
    ['the copies’ slots would not go', 'copy_1\n', 'Could not drop the copies\' slots'],
    ['the saved database would not load', '', 'Could not put the database back'],
  ])('keeps the app stopped after a way back that failed because %s, until it runs again', async (_why, slots, line) => {
    const s = stand(ENV);
    writeFileSync(join(s.dir, 'slots'), slots);
    const back = await runUpdaterStep(s, 'ID=u1 VERSION=0.4.1 PREVIOUS=0.4.0 BEFORE=19 BACKUP= WORK=$TMPDIR; go_back', { STUB_SLOTS_STAY: '1', HORNHOOF_DROP_WAIT: '0' });
    expect(back.code, back.out).toBe(0);
    expect(back.out).toContain(line);
    writeFileSync(s.log, '');
    await looks(s, [0, 600, 7200], [stopped('app'), stopped('keeper')]);
    expect(starts(s).filter(c => c.includes('app1'))).toEqual([]);
    expect(starts(s)).toContain('docker start keeper1');
    /* Once a person has it running again, it is looked after as before. */
    await looks(s, [7300], [running('app')]);
    await looks(s, [7400, 7520], [stopped('app')]);
    expect(starts(s)).toContain('docker start app1');
  });

  /* The database went back to the copy, and the build from before would not go in: the app of the new build stands
     stopped on the database of before, and its settings still name it. */
  it('keeps the app stopped after a way back that put the database back but could not put the build from before in', async () => {
    const s = stand(ENV);
    const back = await runUpdaterStep(s, 'ID=u1 VERSION=0.4.1 PREVIOUS=0.4.0 BEFORE=19 WORK=$TMPDIR BACKUP=$TMPDIR/before.sql.gz; printf "SELECT 1;\\n" | gzip > "$BACKUP"; go_back', { STUB_INSTALLER_FAILS: '1', HORNHOOF_DROP_WAIT: '0' });
    expect(back.code, back.out).toBe(0);
    expect(back.out).toContain('so it goes back to the copy saved before the update.');
    expect(back.out).toContain('Could not go back to 0.4.0 either.');
    writeFileSync(s.log, '');
    await looks(s, [0, 600, 7200], [stopped('app'), stopped('keeper')]);
    expect(starts(s).filter(c => c.includes('app1'))).toEqual([]);
    expect(starts(s)).toContain('docker start keeper1');
  });

  it('forgets the trouble of a service that has no container left, as after a wipe', async () => {
    const s = stand(ENV);
    await looks(s, [0, 120], [stopped('app'), running('keeper')]);
    expect(told(s)).toHaveLength(1);
    await looks(s, [150], [running('keeper')]);
    expect(told(s)).toEqual([]);
  });

  it('tells the company the latest twenty troubles at most', async () => {
    const s = stand(ENV);
    const many = Array.from({ length: 22 }, (_, i) => stopped(`part${String(i).padStart(2, '0')}`));
    await looks(s, [0, 120], many);
    expect(told(s).map(i => i.service)).toEqual(many.slice(2).map(c => c.service));
  });

  it('says so when a service will not start, and counts the try', async () => {
    const s = stand(ENV);
    const said = await looks(s, [0, 120, 240], [stopped('keeper')], { STUB_START_FAILS: 'keeper1' });
    expect(count(said, 'Could not start keeper.')).toBe(2);
    expect(told(s)[0]).toMatchObject({ restarts: 2 });
  });

  /* The control folder is shared with the app and the keeper, so a link may stand at the name of the report. */
  it('writes its report over a link in its place, never into the file the link names', async () => {
    const s = stand(ENV);
    const settings = join(s.dir, 'settings.env');
    writeFileSync(settings, 'HORNHOOF_SECRET=sample\n');
    symlinkSync(settings, reportFile(s));
    await looks(s, [0, 120], [stopped('keeper')]);
    expect(readFileSync(settings, 'utf8')).toBe('HORNHOOF_SECRET=sample\n');
    expect(lstatSync(reportFile(s)).isSymbolicLink()).toBe(false);
    expect(told(s)).toHaveLength(1);
  });

  it('runs in the updater that watches', async () => {
    const s = stand(ENV);
    await looks(s, [-120], [stopped('keeper')]);
    const loop = startLoop(s, { STUB_COMPUTER_NOW: String(NOW), STUB_SERVICE_CONTAINERS: containers([stopped('keeper')]) });
    await until(() => loop.calls().includes('docker start keeper1'));
  });
});
