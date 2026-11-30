import net, { type AddressInfo } from 'node:net';
import { onTestFinished } from 'vitest';

/* A Postgres that speaks just enough of the wire protocol for the keeper's statements: it lets a session in after
   connectMs, and answers each statement with one row after answerMs of it, as a busy disk makes a commit wait. The row
   has the one column the statement names after AS, or ?column?; synthetic values only. */

type Answer = { ms: number; row: Record<string, string> };
type Options = { connectMs?: number; answer: (text: string) => Answer };

const message = (type: string, body: Buffer = Buffer.alloc(0)): Buffer => {
  const head = Buffer.alloc(5);
  head.write(type, 0, 'latin1');
  head.writeInt32BE(body.length + 4, 1);
  return Buffer.concat([head, body]);
};
const int16 = (n: number): Buffer => {
  const b = Buffer.alloc(2);
  b.writeInt16BE(n);
  return b;
};
const int32 = (n: number): Buffer => {
  const b = Buffer.alloc(4);
  b.writeInt32BE(n);
  return b;
};
const cstring = (text: string): Buffer => Buffer.from(`${text}\0`, 'utf8');

/* One row of text columns. */
function rowOf(row: Record<string, string>): Buffer[] {
  const names = Object.keys(row);
  /* A whole number goes as int4, which the client reads as a number; anything else as text. */
  const typeOf = (value: string): number => (/^-?\d+$/.test(value) ? 23 : 25);
  const fields = names.map(name => Buffer.concat([cstring(name), int32(0), int16(0), int32(typeOf(row[name]!)), int16(-1), int32(-1), int16(0)]));
  const values = names.map(name => Buffer.concat([int32(Buffer.byteLength(row[name]!)), Buffer.from(row[name]!, 'utf8')]));
  return [message('T', Buffer.concat([int16(names.length), ...fields])), message('D', Buffer.concat([int16(names.length), ...values])), message('C', cstring('SELECT 1'))];
}

const READY = message('Z', Buffer.from('I'));

export async function slowPostgres(opts: Options): Promise<{ url: string; statements: string[] }> {
  const statements: string[] = [];
  const open = new Set<net.Socket>();
  const later = (ms: number, then: () => void): void => {
    const timer = setTimeout(then, ms);
    onTestFinished(() => clearTimeout(timer));
  };
  const server = net.createServer(socket => {
    open.add(socket);
    socket.on('error', () => {});
    socket.on('close', () => open.delete(socket));
    let pending = Buffer.alloc(0);
    let started = false;
    let text = '';
    const send = (chunks: Buffer[]): void => {
      if (!socket.destroyed) socket.write(Buffer.concat(chunks));
    };
    const answer = (prefix: Buffer[]): void => {
      const said = opts.answer(text);
      statements.push(text);
      later(said.ms, () => send([...prefix, ...rowOf(said.row), READY]));
    };
    socket.on('data', chunk => {
      pending = Buffer.concat([pending, chunk]);
      for (;;) {
        if (!started) {
          if (pending.length < 4 || pending.length < pending.readInt32BE(0)) return;
          pending = pending.subarray(pending.readInt32BE(0));
          started = true;
          later(opts.connectMs ?? 0, () => send([message('R', int32(0)), READY]));
          continue;
        }
        if (pending.length < 5 || pending.length < 1 + pending.readInt32BE(1)) return;
        const type = String.fromCharCode(pending[0]!);
        const body = pending.subarray(5, 1 + pending.readInt32BE(1));
        pending = pending.subarray(1 + pending.readInt32BE(1));
        if (type === 'Q') {
          text = body.subarray(0, body.indexOf(0)).toString('utf8');
          answer([]);
        } else if (type === 'P') {
          const name = body.indexOf(0);
          text = body.subarray(name + 1, body.indexOf(0, name + 1)).toString('utf8');
        } else if (type === 'S') {
          answer([message('1'), message('2')]);
        } else if (type === 'X') {
          socket.end();
        }
      }
    });
  });
  await new Promise<void>(resolve => server.listen(0, '127.0.0.1', resolve));
  onTestFinished(() => {
    for (const socket of open) socket.destroy();
    server.close();
  });
  const { port } = server.address() as AddressInfo;
  return { url: `postgres://keeper:secret@127.0.0.1:${port}/company`, statements };
}
