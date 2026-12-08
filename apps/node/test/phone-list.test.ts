import { describe, expect, it } from 'vitest';
import { PhoneServerMessage, type PhoneReply } from '@hornhoof/protocol';
import { ADB_SERVER_DOWN, PhoneAdb, type AdbCall } from '../src/phones/adb.js';
import { PhoneExecutor } from '../src/phones/executor.js';

const CABLE = 'ZY22CABLE01';
const NETWORK = '192.168.1.80:5555';
const OTHER = 'D6OTHER0001';
const id = (n: number) => `${String(n).repeat(8)}-${String(n).repeat(4)}-4${String(n).repeat(3)}-8${String(n).repeat(3)}-${String(n).repeat(12)}`;

/* What `adb devices -l` printed on a machine with a phone on a cable, one by wireless debugging and someone else's phone. */
const RECORDED = {
  present: `List of devices attached\n${CABLE}            device usb:1-1 product:fogos_g model:moto_g35_5G device:fogos transport_id:3\n${NETWORK}      device product:husky model:Pixel_8 device:husky transport_id:4\n${OTHER}            device usb:1-2 product:ELS model:ELS_NX9 device:HWELS transport_id:2\n\n`,
  missing: `List of devices attached\n${OTHER}            device usb:1-2 product:ELS model:ELS_NX9 device:HWELS transport_id:2\n\n`,
  unauthorized: `List of devices attached\n${CABLE}            unauthorized usb:1-1 transport_id:5\n${OTHER}            device usb:1-2 product:ELS model:ELS_NX9 device:HWELS transport_id:2\n\n`,
  offline: `List of devices attached\n${CABLE}            offline usb:1-1 transport_id:5\n${NETWORK}      offline transport_id:4\n\n`,
};

/* A node whose adb prints what the test set last, and keeps every call our code made. A reconnect of a phone makes adb print
   afterReconnect from then on, as a phone that answers again, or each of a list of listings in turn and the last from then
   on; the clock and the pause are the test's. */
function node(afterReconnect?: string | string[]) {
  const calls: AdbCall[] = [];
  let printed = RECORDED.present;
  let next: string[] = [];
  let gone = false;
  const adb = new PhoneAdb(async call => {
    calls.push(call);
    if (call.args.at(-1) === 'reconnect' && afterReconnect !== undefined) next = [afterReconnect].flat();
    if (call.args.join(' ') === 'devices -l' && next.length) printed = next.length > 1 ? next.shift()! : next[0]!;
    if (gone && call.args.join(' ') === 'devices -l') throw new Error(ADB_SERVER_DOWN);
    return Buffer.from(call.args.join(' ') === 'devices -l' ? printed : '');
  });
  const out: PhoneReply[] = [];
  const clock = { now: 1_000_000, waited: 0 };
  const phones = new PhoneExecutor({ adb, send: m => { if (m.type === 'phone.reply') out.push(m); }, now: () => clock.now, pause: async ms => { clock.waited += ms; clock.now += ms; } });
  let n = 0;
  const list = async (serials = [CABLE, NETWORK]) => {
    const requestId = id(++n % 10);
    await phones.handle({ type: 'phone.list', requestId, serials });
    return out.findLast(m => m.requestId === requestId);
  };
  const said = () => calls.map(c => c.args.join(' '));
  return { calls, said, clock, list, prints: (output: string) => { printed = output; }, serverGone: (value: boolean) => { gone = value; } };
}

describe('the phones the node\'s adb lists now', () => {
  it('takes a list request from the server', () => {
    expect(PhoneServerMessage.safeParse({ type: 'phone.list', requestId: id(1), serials: [CABLE, NETWORK] }).success).toBe(true);
    expect(PhoneServerMessage.safeParse({ type: 'phone.list', requestId: id(1), serials: ['not a serial'] }).success).toBe(false);
  });

  it('tells which of the asked phones adb lists and in what state: there, gone, unauthorized, offline and back again', async () => {
    const n = node();
    expect(await n.list()).toEqual({ type: 'phone.reply', requestId: id(1), status: 'ok', devices: [
      { serial: NETWORK, status: 'device', model: 'Pixel_8' }, { serial: CABLE, status: 'device', model: 'moto_g35_5G' },
    ] });
    n.prints(RECORDED.missing);
    expect(await n.list()).toMatchObject({ status: 'ok', devices: [] });
    n.prints(RECORDED.unauthorized);
    expect(await n.list()).toMatchObject({ status: 'ok', devices: [{ serial: CABLE, status: 'unauthorized', model: null }] });
    n.prints(RECORDED.offline);
    expect(await n.list()).toMatchObject({ status: 'ok', devices: [{ serial: NETWORK, status: 'offline' }, { serial: CABLE, status: 'offline' }] });
    n.prints(RECORDED.present);
    expect(await n.list()).toMatchObject({ status: 'ok', devices: [{ serial: NETWORK, status: 'device' }, { serial: CABLE, status: 'device' }] });
  });

  it('names no phone the server did not ask about', async () => {
    const n = node();
    expect(JSON.stringify(await n.list([CABLE]))).not.toContain(OTHER);
    expect(JSON.stringify(await n.list([CABLE]))).not.toContain(NETWORK);
  });

  it('only reads the list: it connects to no address and asks no phone anything', async () => {
    const n = node();
    await n.list();
    n.prints(RECORDED.missing);
    await n.list();
    expect(n.calls.map(c => c.args.join(' '))).toEqual(['devices -l', 'devices -l']);
  });

  it('answers failed when adb itself cannot list', async () => {
    const phones = new PhoneExecutor({ adb: new PhoneAdb(async () => { throw new Error('adb is not installed'); }), send: m => out.push(m as PhoneReply) });
    const out: PhoneReply[] = [];
    await phones.handle({ type: 'phone.list', requestId: id(7), serials: [CABLE] });
    expect(out).toEqual([{ type: 'phone.reply', requestId: id(7), status: 'failed' }]);
  });

  describe('why a phone is not there', () => {
    it('says the computer\'s adb server did not answer, names no phone then, and lists them again once it answers', async () => {
      const n = node();
      n.serverGone(true);
      expect(await n.list()).toEqual({ type: 'phone.reply', requestId: id(1), status: 'ok', devices: [], adbServer: 'down' });
      n.serverGone(false);
      expect(await n.list()).toMatchObject({ status: 'ok', devices: [{ serial: NETWORK, status: 'device' }, { serial: CABLE, status: 'device' }] });
      expect(await n.list()).not.toHaveProperty('adbServer');
    });

    it('lists a phone that waits for its owner to allow debugging as unauthorized, and does nothing to it', async () => {
      const n = node();
      n.prints(RECORDED.unauthorized);
      expect(await n.list([CABLE])).toMatchObject({ status: 'ok', devices: [{ serial: CABLE, status: 'unauthorized' }] });
      expect(n.said()).toEqual(['devices -l']);
    });

    it('asks adb to reconnect a phone it lists as offline, and lists it ready when it answers again, with no word to a person', async () => {
      const n = node(RECORDED.present);
      n.prints(RECORDED.offline);
      expect(await n.list([CABLE])).toMatchObject({ status: 'ok', devices: [{ serial: CABLE, status: 'device' }] });
      expect(n.said()).toEqual(['devices -l', `-s ${CABLE} reconnect`, 'devices -l']);
    });

    it('names a phone that stays offline after its reconnect, looks for no more than a few seconds, and kicks it again only after half a minute', async () => {
      const n = node();
      n.prints(RECORDED.offline);
      expect(await n.list([CABLE])).toMatchObject({ status: 'ok', devices: [{ serial: CABLE, status: 'offline' }] });
      expect(n.said().filter(call => call.endsWith('reconnect'))).toEqual([`-s ${CABLE} reconnect`]);
      expect(n.clock.waited).toBeLessThanOrEqual(3_000);
      await n.list([CABLE]);
      expect(n.said().filter(call => call.endsWith('reconnect'))).toHaveLength(1);
      n.clock.now += 31_000;
      await n.list([CABLE]);
      expect(n.said().filter(call => call.endsWith('reconnect'))).toHaveLength(2);
    });

    it('waits for a phone that adb does not list for a moment after its reconnect, and lists it ready once it is back', async () => {
      const n = node([RECORDED.missing, RECORDED.present]);
      n.prints(RECORDED.offline);
      expect(await n.list([CABLE])).toMatchObject({ status: 'ok', devices: [{ serial: CABLE, status: 'device' }] });
      expect(n.said()).toEqual(['devices -l', `-s ${CABLE} reconnect`, 'devices -l', 'devices -l']);
    });

    it('names a phone offline that adb still does not list when it stops looking after the reconnect: it was not unplugged', async () => {
      const n = node(RECORDED.missing);
      n.prints(RECORDED.offline);
      expect(await n.list([CABLE])).toMatchObject({ status: 'ok', devices: [{ serial: CABLE, status: 'offline' }] });
      expect(n.clock.waited).toBeLessThanOrEqual(3_000);
    });

    it('reconnects only the offline phones it was asked about', async () => {
      const n = node();
      n.prints(RECORDED.offline);
      await n.list([CABLE]);
      expect(n.said().filter(call => call.endsWith('reconnect'))).toEqual([`-s ${CABLE} reconnect`]);
    });

    it('lists no phone that adb does not list, and has nothing to reconnect', async () => {
      const n = node();
      n.prints(RECORDED.missing);
      expect(await n.list([CABLE])).toEqual({ type: 'phone.reply', requestId: id(1), status: 'ok', devices: [] });
      expect(n.said()).toEqual(['devices -l']);
    });
  });
});
