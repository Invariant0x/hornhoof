import { spawn } from 'node:child_process';
import { createServer } from 'node:http';

const banner = [
  '#   #   ###   ####   #   #   #   #   ###    ###   #####',
  '#   #  #   #  #   #  ##  #   #   #  #   #  #   #  #    ',
  '#####  #   #  ####   # # #   #####  #   #  #   #  #### ',
  '#   #  #   #  #  #   #  ##   #   #  #   #  #   #  #    ',
  '#   #   ###   #   #  #   #   #   #   ###    ###   #    ',
];
const usage = 'Usage: node start.mjs';
const host = '127.0.0.1';

function openBrowser(url) {
  let command;
  let args = [url];
  if (process.platform === 'darwin') {
    command = 'open';
  } else if (process.platform === 'win32' || process.env.WSL_DISTRO_NAME) {
    command = 'rundll32.exe';
    args = ['url.dll,FileProtocolHandler', url];
  } else if (process.platform === 'linux' && (process.env.DISPLAY || process.env.WAYLAND_DISPLAY)) {
    command = 'xdg-open';
  }

  if (!command || !process.stdout.isTTY) {
    console.log('  Open in your browser:');
  } else {
    console.log('  Opening your browser...');
    const child = spawn(command, args, { stdio: 'ignore', windowsHide: true });
    const failed = () => console.error('  Could not open the browser. Open the address above.');
    child.once('error', failed);
    child.once('exit', code => { if (code !== 0) failed(); });
    child.unref();
  }
  console.log('  ' + url + '\n');
}

function launch() {
  const tty = process.stdout.isTTY && process.env.TERM !== 'dumb';
  const wide = tty && process.stdout.columns >= banner[0].length + 3;
  const name = wide ? banner.map(row => '  ' + row.trimEnd()).join('\n') : '  HORNHOOF';
  const color = tty && !('NO_COLOR' in process.env) && process.stdout.hasColors();
  console.log('\n' + (color ? '\x1b[1;36m' + name + '\x1b[0m' : name));
  console.log('  First launch\n');
  console.log('  Starting local server...');

  const server = createServer((req, res) => {
    if (req.method !== 'GET' && req.method !== 'HEAD') {
      res.writeHead(405, { Allow: 'GET, HEAD' }).end();
    } else if (req.url.split('?')[0] !== '/') {
      res.writeHead(404).end();
    } else {
      res.writeHead(200, { 'Content-Type': 'text/plain; charset=utf-8', 'Cache-Control': 'no-store' });
      res.end('Hornhoof\nLocal server ready\n');
    }
  });
  server.on('error', error => {
    console.error('  Could not start the local server (' + (error.code ?? error.message) + ')');
    process.exitCode = 1;
  });
  server.listen(0, host, () => {
    console.log('  [OK] Local server ready');
    openBrowser('http://' + host + ':' + server.address().port + '/');
    console.log('  Ctrl+C to stop');
    process.once('SIGINT', () => {
      server.close(() => console.log('\n  Server stopped'));
      server.closeAllConnections();
    });
  });
}

const args = process.argv.slice(2);
if (args.length === 0) launch();
else if (args.length === 1 && args[0] === '--help') console.log(usage);
else {
  console.error(usage);
  process.exitCode = 2;
}
