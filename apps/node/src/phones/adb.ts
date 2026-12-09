import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { chmodSync, existsSync, lstatSync, mkdirSync, writeFileSync } from 'node:fs';
import { connect } from 'node:net';
import { dirname, join } from 'node:path';
import { PhoneOperation, PhoneSerial, networkEndpoint, type PhoneDevice, type PhoneReadinessIssue } from '@hornhoof/protocol';
import { readReadiness, readinessScript } from './readiness.js';
import { phoneTextSteps, type TextStep } from './text.js';
export { PhoneOperation, PhoneSerial, networkEndpoint, type PhoneDevice } from '@hornhoof/protocol';

export type AdbCall = { args: string[]; input?: string; signal: AbortSignal; timeoutMs?: number };
/* next: where the untyped rest of the text starts, in code points of the text as sent. */
export type PhoneTyped = { next: number; failure?: 'phone_adb_failed' | 'phone_keyboard_unavailable' };
export type AdbRun = (call: AdbCall) => Promise<Buffer>;

/* The phone's own PNG of a whole screen of a photo, up to 10.4 MB at 1080x2400, comes whole before the node shrinks it. */
export const ADB_MAX_BYTES = 16 * 1024 * 1024;
const ADB_TIMEOUT_MS = 15_000;

/* Remote shell arguments are quoted even though adb itself starts with shell:false. */
export const shellWord = (value: string): string => `'${value.replaceAll("'", "'\\''")}'`;

/* What adb says on stderr goes, as text, to whoever listens for it, and nowhere else. */
const stderrTo = (heard?: (text: string) => void) => (chunk: Buffer) => { heard?.(chunk.toString('latin1')); };

/* No stdout, stderr, script or adb error object is logged or returned on failure. heard is given what adb says on stderr. */
export const adbRunner = (executable: string, environment?: NodeJS.ProcessEnv, heard?: (text: string) => void): AdbRun => call => new Promise((resolve, reject) => {
  if (call.signal.aborted) return reject(new Error('phone_cancelled'));
  const child = spawn(executable, call.args, { stdio: ['pipe', 'pipe', 'pipe'], shell: false, signal: call.signal, killSignal: 'SIGKILL', ...(environment ? { env: environment } : {}) });
  const chunks: Buffer[] = [];
  let bytes = 0;
  let failed = false;
  const fail = () => { failed = true; child.kill('SIGKILL'); };
  const timer = setTimeout(fail, Math.min(call.timeoutMs ?? ADB_TIMEOUT_MS, ADB_TIMEOUT_MS));
  child.stdout.on('data', (chunk: Buffer) => {
    bytes += chunk.length;
    if (bytes > ADB_MAX_BYTES) fail();
    else chunks.push(chunk);
  });
  child.stderr.on('data', stderrTo(heard));
  child.stdin.on('error', () => {});
  // Abort also emits error before close. The receipt must wait until the process has actually closed.
  child.on('error', () => { failed = true; });
  child.on('close', code => {
    clearTimeout(timer);
    if (failed || code !== 0 || call.signal.aborted) reject(new Error('phone_adb_failed'));
    else resolve(Buffer.concat(chunks));
  });
  child.stdin.end(call.input ?? '');
});

export function privateAdbEnvironment(keyDir: string): NodeJS.ProcessEnv {
  const socketDir = join('/tmp', `hornhoof-adb-${createHash('sha256').update(`${process.getuid?.()}:${keyDir}`).digest('hex').slice(0, 24)}`);
  return { ...process.env, ANDROID_USER_HOME: keyDir, ADB_SERVER_SOCKET: `localfilesystem:${socketDir}/server`, ADB_TRACE: '', ADB_VENDOR_KEYS: '' };
}

/* What a call says when the adb server of the machine, the one that sees the phone, did not answer: as a call that failed, but
   one the node knows the reason of. */
export const ADB_SERVER_DOWN = 'phone_adb_server_down';
/* How long a call waits, once, for a server that is starting again. */
const SERVER_BACK_MS = 1_500;

/* Whether an adb server answers on a socket: the server is asked its version, which is no more than what `adb start-server`
   asks, and it must say OKAY. A socket file nobody listens on, none, or one that takes the connection and closes it again, as a
   forward does whose server behind it is gone, is no server. */
export function socketAnswers(path: string, timeoutMs = 1_000): Promise<boolean> {
  return new Promise(resolve => {
    const socket = connect({ path });
    let heard = '';
    const done = (answered: boolean) => { socket.destroy(); resolve(answered); };
    socket.setTimeout(timeoutMs, () => { done(false); });
    socket.once('connect', () => { socket.write('000chost:version'); });
    socket.on('data', chunk => {
      heard += chunk.toString('latin1');
      if (heard.length >= 4) done(heard.startsWith('OKAY'));
    });
    socket.once('close', () => { done(false); });
    socket.once('error', () => { done(false); });
  });
}

type ServerLink = { answers(path: string): Promise<boolean>; pause(ms: number): Promise<void> };
const SERVER_LINK: ServerLink = { answers: socketAnswers, pause: ms => new Promise(resolve => { setTimeout(resolve, ms); }) };

/* The folders of the node's own adb server, and of its keys, made for the node's user alone. */
function prepareAdbDirectories(keyDir: string, env: NodeJS.ProcessEnv): void {
  for (const directory of [keyDir, dirname(env.ADB_SERVER_SOCKET!.slice('localfilesystem:'.length))]) {
    mkdirSync(directory, { recursive: true, mode: 0o700 });
    const stat = lstatSync(directory);
    if (!stat.isDirectory() || stat.uid !== process.getuid?.()) throw new Error('phone_adb_directory_invalid');
    chmodSync(directory, 0o700);
  }
}

/* The machine's adb server as the calls of one node see it: wanted once its socket is there or the node used it before, and
   answering when its socket does, after a wait of a moment, once, for a server that is starting again. */
function machineServer(host: string, usedMark: string, link: ServerLink) {
  let used = existsSync(usedMark);
  const listening = async (): Promise<boolean> => {
    if (!existsSync(host) || !await link.answers(host)) return false;
    if (!used) writeFileSync(usedMark, '', { mode: 0o600 });
    used = true;
    return true;
  };
  return {
    wanted: () => used || existsSync(host),
    async answers(signal: AbortSignal): Promise<void> {
      for (let attempt = 0; attempt < 2; attempt++) {
        if (await listening()) return;
        if (signal.aborted) throw new Error('phone_cancelled');
        if (attempt === 0) await link.pause(SERVER_BACK_MS);
      }
      throw new Error(ADB_SERVER_DOWN);
    },
  };
}

/* What an adb client says as it starts a server of its own on its socket: it found none there, or one of another version,
   which it stopped. A phone can say these words too: with adb's shell protocol, what the phone's shell writes on stderr comes
   out on adb's own stderr, so they alone never stop a server. */
const OWN_SERVER_STARTED = /^\* daemon (not running|started successfully)/m;
/* The socket file as it is now, or none: a server that starts on a socket removes its file and makes its own there, which no
   words of a phone do. */
const socketFile = (path: string): string => {
  try {
    const { dev, ino, ctimeNs } = lstatSync(path, { bigint: true });
    return [dev, ino, ctimeNs].join(':');
  } catch {
    return '';
  }
};
/* The first words adb says on stderr are enough to know whether it started a server. */
const HEARD_MAX = 4_096;

/* Calls on the machine's adb server. A client that finds no server on that socket, the machine's gone in the moment after it
   answered, or one of another version, starts a server of its own there: the node's, which sees no phone and stays, answering
   in the machine's place. A call that started one, as adb says and as its socket file made anew shows, stops it at once and
   says the machine's server did not answer. */
function machineCalls(executable: string, host: string, environment: NodeJS.ProcessEnv): AdbRun {
  const stop = adbRunner(executable, environment);
  return async call => {
    let said = '';
    const run = adbRunner(executable, environment, text => { if (said.length < HEARD_MAX) said += text; });
    const before = socketFile(host);
    const startedOwn = () => OWN_SERVER_STARTED.test(said) && socketFile(host) !== before;
    try {
      const output = await run(call);
      if (!startedOwn()) return output;
    } catch (error) {
      if (!startedOwn()) throw error;
    }
    await stop({ args: ['kill-server'], signal: new AbortController().signal }).catch(() => undefined);
    throw new Error(ADB_SERVER_DOWN);
  };
}

/* The adb server itself must not expose an unrestricted TCP port to the node's agent users. On the machine a phone is
   plugged into by cable, its administrator may put a socket to that machine's own adb server into keyDir as host.sock;
   while it answers, the node uses that server, the only one that sees the phone. Once the node has used it, it never takes
   its own server in its place: that one sees no phone, and a phone the machine's server showed would seem unplugged. That
   the node used it is kept beside its socket, as host.used, so it holds when the node starts again before a machine that
   rebooted put its socket back; removing both gives the node its own server again. A call with the machine's server away
   waits a moment, once, for it to come back, and says it did not answer. Each call looks for the socket afresh, so the
   machine's server is used again as soon as it answers, and no call goes to a socket nobody listens on; a server a client
   starts of its own there all the same, the machine's gone in the moment after it answered, is stopped at once. */
export function privateAdb(executable: string, keyDir: string, link: ServerLink = SERVER_LINK): AdbRun {
  const env = privateAdbEnvironment(keyDir);
  prepareAdbDirectories(keyDir, env);
  const host = join(keyDir, 'host.sock');
  const machine = machineServer(host, join(keyDir, 'host.used'), link);
  const own = adbRunner(executable, env), shared = machineCalls(executable, host, { ...env, ADB_SERVER_SOCKET: `localfilesystem:${host}` });
  return async call => {
    if (!machine.wanted()) return own(call);
    await machine.answers(call.signal);
    return shared(call);
  };
}

/* The keyboard app for characters Android's input text cannot type, including Russian and emoji. */
const KEYBOARD_APP = 'com.android.adbkeyboard';
const KEYBOARD_IME = `${KEYBOARD_APP}/.AdbIME`;
/* Every step starts an Android process. A few per call keep each call far from the adb deadline. */
const STEPS_PER_CALL = 4;
/* A call that is cut off may already have typed part of its steps, so every step starts with this much time for it. */
const STEP_MS = 1_500;
const BATCH_TIMEOUT_MS = STEPS_PER_CALL * STEP_MS;
const RESTORE_KEYBOARD_MS = 1_500;

/* Android expands %s even in a quoted word. Give each ASCII fragment its own step and source offset. */
function splitAsciiTextStep(step: TextStep): TextStep[] {
  if (step.kind === 'enter') return [step];
  let end = step.end - step.text.length;
  return step.text.split(/(?<=%)(?=s)/).map(text => {
    end += text.length;
    return { kind: 'text', text, end };
  });
}

function stepCommand(step: TextStep, keyboard: boolean): string {
  if (step.kind === 'enter') return `input keyevent${' KEYCODE_ENTER'.repeat(step.count)}`;
  if (keyboard) return `am broadcast -a ADB_INPUT_B64 --es msg '${Buffer.from(step.text).toString('base64')}' >/dev/null`;
  return `input text ${shellWord(step.text.replaceAll(' ', '%s'))}`;
}

export class PhoneAdb {
  /* keyboard: the local path of the keyboard app, put on a phone the first time it types such a text. */
  constructor(private readonly run: AdbRun, private readonly keyboard?: () => Promise<string>) {}

  async pair(endpoint: string, code: string, signal: AbortSignal): Promise<'paired' | 'needs_person'> {
    if (!networkEndpoint(endpoint) || !/^[0-9]{6}$/.test(code)) throw new Error('phone_pairing_invalid');
    const output = await this.execute({ args: ['pair', endpoint], input: `${code}\n`, signal });
    return output.toString().includes(`Successfully paired to ${endpoint}`) ? 'paired' : 'needs_person';
  }

  async identity(serial: string, signal: AbortSignal, deadline?: number): Promise<string | null> {
    if (serial.startsWith('emulator-')) return null;
    const qemu = await this.call(serial, ['shell', 'getprop', 'ro.kernel.qemu'], signal, undefined, deadline);
    if (qemu.toString().trim() === '1') return null;
    const [number, maker] = await Promise.all([
      this.call(serial, ['shell', 'getprop', 'ro.serialno'], signal, undefined, deadline),
      this.call(serial, ['shell', 'getprop', 'ro.product.manufacturer'], signal, undefined, deadline),
    ]);
    const hardware = number.toString().trim();
    const manufacturer = maker.toString().trim().toLowerCase();
    if (!/^[A-Za-z0-9][A-Za-z0-9._-]{3,199}$/.test(hardware) || /^(unknown|null|none)$/i.test(hardware) || !/^[\p{L}\p{N} ._-]{1,100}$/u.test(manufacturer)) return null;
    return createHash('sha256').update(`android:${manufacturer}:${hardware}`).digest('hex');
  }

  async connect(endpoint: string, signal: AbortSignal): Promise<'connected' | 'needs_person'> {
    if (!networkEndpoint(endpoint)) throw new Error('phone_endpoint_invalid');
    const output = await this.execute({ args: ['connect', endpoint], signal });
    return output.toString().trim().replace(/^already /, '') === `connected to ${endpoint}` ? 'connected' : 'needs_person';
  }

  /* Asks adb to drop its connection to a phone it lists as offline and make it again, as pulling the cable would. */
  async reconnect(serial: string, signal: AbortSignal): Promise<void> {
    await this.call(serial, ['reconnect'], signal);
  }

  async devices(signal: AbortSignal, deadline?: number): Promise<PhoneDevice[]> {
    const output = await this.execute({ args: ['devices', '-l'], signal, timeoutMs: this.timeout(deadline) });
    return output.toString().split(/\r?\n/).flatMap(line => {
      const match = /^(\S+)\s+(device|offline|unauthorized)(?:\s+(.*))?$/.exec(line);
      if (!match || !PhoneSerial.safeParse(match[1]).success) return [];
      const model = /(?:^|\s)model:([A-Za-z0-9_-]{1,100})(?:\s|$)/.exec(match[3] ?? '')?.[1] ?? null;
      return [{ serial: match[1]!, status: match[2] as PhoneDevice['status'], model }];
    }).sort((a, b) => a.serial.localeCompare(b.serial, 'en'));
  }

  async tree(serial: string, signal: AbortSignal, deadline?: number): Promise<string> {
    const output = await this.call(serial, ['exec-out', 'uiautomator', 'dump', '/dev/tty'], signal, undefined, deadline);
    if (output.length > 2 * 1024 * 1024) throw new Error('phone_tree_too_large');
    return output.toString();
  }

  async readiness(serial: string, signal: AbortSignal): Promise<PhoneReadinessIssue[]> {
    return readReadiness(await this.call(serial, ['shell', 'sh'], signal, readinessScript));
  }

  screenshot(serial: string, signal: AbortSignal, deadline?: number): Promise<Buffer> {
    return this.call(serial, ['exec-out', 'screencap', '-p'], signal, undefined, deadline);
  }

  async act(serial: string, input: unknown, signal: AbortSignal): Promise<void> {
    const op = PhoneOperation.parse(input);
    if (op.kind === 'capture' || op.kind === 'text') throw new Error('phone_operation_is_not_an_action');
    await this.call(serial, ['shell'], signal, await this.script(serial, op, signal));
  }

  /* A partial reply ends after a completed step. A timed-out batch is a failure with the last confirmed position.
     The first call takes the steps that fit before deadline, a later one starts only with its full limit.
     The phone gets its own keyboard back by restoreBy. */
  async type(serial: string, text: string, signal: AbortSignal, deadline = Infinity, restoreBy = deadline): Promise<PhoneTyped> {
    PhoneSerial.parse(serial);
    PhoneOperation.parse({ kind: 'text', text });
    const textSteps = phoneTextSteps(text);
    const keyboard = textSteps.some(step => step.kind === 'text' && /[^\x20-\x7e]/.test(step.text));
    const steps = keyboard ? textSteps : textSteps.flatMap(splitAsciiTextStep);
    const batchDeadline = keyboard ? deadline - RESTORE_KEYBOARD_MS : deadline;
    let own: string | undefined;
    let next = 0;
    try {
      if (keyboard) {
        const setupDeadline = batchDeadline - STEP_MS;
        own = await this.ownKeyboard(serial, signal, setupDeadline);
        await this.call(serial, ['shell'], signal, `set -e\nime enable ${KEYBOARD_IME} >/dev/null\nime set ${KEYBOARD_IME} >/dev/null\nsleep 1\n`, setupDeadline);
      }
      for (let at = 0; at < steps.length;) {
        const now = Date.now();
        const room = batchDeadline - now;
        const count = at === 0 ? Math.min(STEPS_PER_CALL, Math.floor(room / STEP_MS)) : room < BATCH_TIMEOUT_MS ? 0 : STEPS_PER_CALL;
        if (count < 1) {
          if (at === 0) throw new Error('phone_adb_failed');
          break;
        }
        const group = steps.slice(at, at + count);
        const script = ['set -e', ...group.flatMap(step => [stepCommand(step, keyboard), 'sleep 0.06']), ''].join('\n');
        await this.call(serial, ['shell'], signal, script, Math.min(now + BATCH_TIMEOUT_MS, batchDeadline));
        next = group.at(-1)!.end;
        at += group.length;
      }
      return { next };
    } catch (error) {
      return { next, failure: error instanceof Error && error.message === 'phone_keyboard_unavailable' ? 'phone_keyboard_unavailable' : 'phone_adb_failed' };
    } finally {
      if (own !== undefined) await this.keyboardOff(serial, own, restoreBy);
    }
  }

  private timeout(deadline?: number): number | undefined {
    if (deadline === undefined || deadline === Infinity) return undefined;
    const remaining = deadline - Date.now();
    if (remaining <= 0) throw new Error('phone_adb_failed');
    return Math.min(remaining, ADB_TIMEOUT_MS);
  }

  private async call(serial: string, args: string[], signal: AbortSignal, input?: string, deadline?: number): Promise<Buffer> {
    PhoneSerial.parse(serial);
    if (signal.aborted) throw new Error('phone_cancelled');
    return this.execute({ args: ['-s', serial, ...args], signal, timeoutMs: this.timeout(deadline), ...(input === undefined ? {} : { input }) });
  }

  private async execute(call: AdbCall): Promise<Buffer> {
    try {
      const output = await this.run(call);
      if (output.length > ADB_MAX_BYTES) throw new Error('phone_output_too_large');
      return output;
    } catch (error) { throw new Error(error instanceof Error && error.message === ADB_SERVER_DOWN ? ADB_SERVER_DOWN : 'phone_adb_failed'); }
  }

  private async script(serial: string, op: Exclude<PhoneOperation, { kind: 'capture' | 'text' }>, signal: AbortSignal): Promise<string> {
    switch (op.kind) {
      case 'tap': return `input tap ${op.x} ${op.y}\n`;
      case 'swipe': return `input swipe ${op.x} ${op.y} ${op.toX} ${op.toY} ${op.ms}\n`;
      case 'key': return `input keyevent KEYCODE_${op.key.toUpperCase()}\n`;
      case 'url': return `am start -a android.intent.action.VIEW -d ${shellWord(op.url)} -p com.android.chrome\n`;
      case 'app': {
        const out = await this.call(serial, ['shell', 'cmd', 'package', 'resolve-activity', '--brief', '-c', 'android.intent.category.LAUNCHER', op.package], signal);
        const component = out.toString().trim().split(/\r?\n/).at(-1) ?? '';
        if (!/^[A-Za-z][A-Za-z0-9_.]*\/[A-Za-z0-9_.]+$/.test(component) || component.split('/')[0] !== op.package) throw new Error('phone_app_unavailable');
        return `am start -n ${shellWord(component)}\n`;
      }
    }
  }

  /* Puts the keyboard app on the phone the first time and names the phone's own keyboard before typing switches to it,
     once for a whole text, as a person picks another keyboard. */
  private async ownKeyboard(serial: string, signal: AbortSignal, deadline: number): Promise<string> {
    if (!(await this.call(serial, ['shell', 'pm', 'path', KEYBOARD_APP], signal, undefined, deadline)).toString().startsWith('package:')) {
      const apk = await this.keyboardPath(deadline);
      if (!apk || !(await this.call(serial, ['install', '-r', apk], signal, undefined, deadline)).toString().includes('Success')) throw new Error('phone_keyboard_unavailable');
    }
    return (await this.call(serial, ['shell', 'settings', 'get', 'secure', 'default_input_method'], signal, undefined, deadline)).toString().trim();
  }

  private async keyboardPath(deadline: number): Promise<string | undefined> {
    if (!this.keyboard) return undefined;
    if (deadline === Infinity) return this.keyboard().catch(() => undefined);
    const remaining = deadline - Date.now();
    if (remaining <= 0) return undefined;
    const pending = this.keyboard().catch(() => undefined);
    let timer!: ReturnType<typeof setTimeout>;
    const expired = new Promise<undefined>(resolve => { timer = setTimeout(() => { resolve(undefined); }, remaining); });
    try { return await Promise.race([pending, expired]); }
    finally { clearTimeout(timer); }
  }

  /* The phone gets its own keyboard back even when typing failed or its session was revoked, so this call has its own signal. */
  private async keyboardOff(serial: string, own: string, deadline: number): Promise<void> {
    const known = /^[A-Za-z0-9._]+\/[A-Za-z0-9._$]+$/.test(own) && own !== KEYBOARD_IME;
    await this.call(serial, ['shell'], new AbortController().signal, known ? `ime set ${shellWord(own)} >/dev/null 2>&1 || ime reset >/dev/null\n` : 'ime reset >/dev/null\n', deadline).catch(() => undefined);
  }
}
