import { Terminal } from '@xterm/xterm';
import '@xterm/xterm/css/xterm.css';
import { fitTerminal, observeTerminalFit } from '../../../apps/web/src/ui/terminal-fit';
import { disposeTerminal } from '../../../apps/web/src/ui/xterm-release';

export function mountLoginTerminal(
  id: string,
  signal: AbortSignal,
  labels: Record<string, string>,
  done: () => void,
): void {
  if (signal.aborted) return;

  const container = document.getElementById('login-terminal')!;
  const status = document.getElementById('login-terminal-status')!;
  const link = document.getElementById('login-terminal-link') as HTMLAnchorElement;

  let disposed = false;
  let buffer = '';
  let urlFound = false;
  let ready = false;
  let onDataDisposable: { dispose(): void } | null = null;
  let pendingCode = '';
  let submitted = false;
  let maskLen = 0;

  const term = new Terminal({ convertEol: true, fontSize: 13, scrollback: 120 });
  term.open(container);
  const fit = (): void => { fitTerminal(term, container); };
  fit();
  const stop = observeTerminalFit(term, container, fit);

  const updateMask = (): void => {
    const target = Math.min(pendingCode.length, 8);
    if (target > maskLen) {
      if (maskLen === 0 && term.cols - term.buffer.active.cursorX <= 8) {
        term.write('\r\n');
      }
      term.write('\u25CF'.repeat(target - maskLen));
    } else if (target < maskLen) {
      term.write('\b \b'.repeat(maskLen - target));
    }
    maskLen = target;
  };

  const setCode = (next: string): void => {
    const tooLong = next.length > 2048;
    pendingCode = tooLong ? '' : next;
    updateMask();
    const label = tooLong ? labels.terminalTooLong : pendingCode ? labels.codeEntered : labels.terminalHint;
    if (status.textContent !== label) status.textContent = label;
  };

  const cleanup = (): void => {
    if (disposed) return;
    disposed = true;
    pendingCode = '';
    maskLen = 0;
    if (onDataDisposable) { onDataDisposable.dispose(); onDataDisposable = null; }
    stop();
    if (socket) {
      socket.onopen = null;
      socket.onmessage = null;
      socket.onerror = null;
      socket.onclose = null;
      if (socket.readyState === WebSocket.OPEN || socket.readyState === WebSocket.CONNECTING) {
        socket.close();
      }
    }
    link.removeEventListener('click', focusInput);
    link.removeAttribute('href');
    link.textContent = '';
    link.hidden = true;
    status.textContent = '';
    status.classList.remove('busy');
    container.hidden = true;
    disposeTerminal(term);
    signal.removeEventListener('abort', onAbort);
  };

  const onAbort = (): void => { cleanup(); };

  const focusInput = (): void => {
    if (!disposed && ready && !submitted) term.focus();
  };

  const expectedHost = id.split('.')[0] === 'antigravity'
    ? 'accounts.google.com'
    : 'claude.ai';

  const parseUrl = (): void => {
    if (urlFound) return;
    const re = /https:\/\/[^\s]+(?=\s)/;
    const match = re.exec(buffer);
    if (!match) return;
    try {
      const parsed = new URL(match[0]);
      if (parsed.protocol !== 'https:') return;
      if (parsed.hostname !== expectedHost) return;
      if (parsed.port || parsed.username || parsed.password) return;
      urlFound = true;
      link.href = match[0];
      link.textContent = labels.visitSite + ' ' + expectedHost;
      link.hidden = false;
    } catch { /* invalid url */ }
  };

  const handleClose = (): void => {
    if (disposed) return;
    cleanup();
    status.textContent = labels.authorization;
    document.getElementById('login-terminal-start')!.hidden = false;
  };

  // Provider pipes have no echo
  const handleInput = (data: string): void => {
    if (disposed || !ready || submitted || !socket || socket.readyState !== WebSocket.OPEN) return;

    if (data === '\r' || data === '\n') {
      if (!pendingCode) return;
      const code = pendingCode;
      pendingCode = '';
      maskLen = 0;
      submitted = true;
      status.textContent = labels.checking;
      status.classList.add('busy');
      socket.send(JSON.stringify({ type: 'input', data: code + '\n' }));
      return;
    }

    if (data === '\x7f' || data === '\x08') {
      return setCode(pendingCode.slice(0, -1));
    }

    if (data === '\x15') {
      return setCode('');
    }

    const trimmed = data.trim();
    if (/^[!-~]+$/.test(trimmed)) {
      return setCode(data.length > 1 ? trimmed : pendingCode + trimmed);
    }
  };

  const handleMessage = (event: MessageEvent): void => {
    if (disposed) return;
    let msg: { type: string; data?: string };
    try { msg = JSON.parse(String(event.data)); } catch { return; }
    if (msg.type === 'ready') {
      ready = true;
      status.textContent = labels.terminalHint;
      status.classList.remove('busy');
      term.focus();
      if (!onDataDisposable) {
        onDataDisposable = term.onData(handleInput);
      }
    } else if (msg.type === 'data') {
      if (msg.data) {
        term.write(msg.data);
        buffer += msg.data;
        if (buffer.length > 8192) {
          buffer = buffer.slice(buffer.length - 8192);
        }
        parseUrl();
      }
    } else if (msg.type === 'saved') {
      cleanup(); done();
    } else if (msg.type === 'failed') {
      handleClose();
    }
  };

  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:';
  const socket = new WebSocket(
    proto + '//' + location.host + '/api/login-terminal/' + encodeURIComponent(id),
  );
  socket.onopen = () => { if (disposed) socket.close(); };
  socket.onmessage = handleMessage;
  socket.onclose = handleClose;
  socket.onerror = handleClose;

  link.addEventListener('click', focusInput);

  signal.addEventListener('abort', onAbort, { once: true });
}
