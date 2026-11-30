import { Worker } from 'node:worker_threads';

export type ProgramCall = (name: string, args: Record<string, unknown>) => Promise<unknown>;
type Message = { type: 'call'; name: string; args: Record<string, unknown> } | { type: 'result'; json: string } | { type: 'error'; error: string };

/* Only the parent has a connection to Hornhoof. The worker runs QuickJS with a
   private Wasm heap and passes one JSON operation across at a time. */
let running = 0;
export async function runToolProgram(code: string, call: ProgramCall | null, signal: AbortSignal, catalog?: readonly unknown[]): Promise<string> {
  signal.throwIfAborted();
  if (running >= 8) throw new Error('The tool program slots are busy. Try again shortly.');
  const worker = new Worker(new URL('./program-worker.mjs', import.meta.url), {
    workerData: { code, catalog }, env: {}, execArgv: [], resourceLimits: { maxOldGenerationSizeMb: 48 },
  });
  running++;
  const stop = AbortSignal.any([signal, AbortSignal.timeout(30_000)]);
  let active = true;
  let cancel: () => void;
  try {
    return await new Promise<string>((resolve, reject) => {
      cancel = () => reject(new Error('Tool program stopped or timed out.'));
      stop.addEventListener('abort', cancel, { once: true });
      worker.once('error', reject);
      worker.once('exit', () => reject(new Error('Tool program exited.')));
      const receive = async (message: Message) => {
        if (!active || stop.aborted) return;
        if (message.type === 'result') return resolve(message.json);
        if (message.type === 'error') return reject(new Error(message.error));
        try {
          if (!call) throw new Error('Search cannot execute operations.');
          const json = JSON.stringify(await call(message.name, message.args));
          if (json === undefined || json.length > 524_288) throw new Error('Tool result is too large.');
          if (active && !stop.aborted) worker.postMessage({ json });
        } catch {
          if (active && !stop.aborted) worker.postMessage({ error: 'Tool call failed.' });
        }
      };
      worker.on('message', (message: Message) => { void receive(message).catch(reject); });
    });
  } finally {
    active = false;
    stop.removeEventListener('abort', cancel!);
    try { await worker.terminate(); } finally { running--; }
  }
}
