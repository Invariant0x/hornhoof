// Runs inside the disposable Hornhoof node. The manager owns the vault and persists a verified login.
import {adapterFor} from '/app/apps/node/dist/providers/index.js';
import {mkdirSync} from 'node:fs';

const home = '/data/home', tools = '/data/tools';
mkdirSync(home,{recursive:true,mode:0o700});
mkdirSync(tools,{recursive:true,mode:0o700});
const adapter = adapterFor(process.argv[1],{home,tools});
const io = {input:process.stdin,output:process.stdout,urlFile:'/tmp/hornhoof-login-url'};
try {
  await adapter.install();
  if (!await adapter.loggedIn()) await adapter.login(io);
  if (await adapter.setupNeeded?.()) await adapter.setup(io);
  if (!await adapter.loggedIn() || await adapter.setupNeeded?.()) throw Error();
} catch {
  // Provider errors can contain authentication output. Keep them out of diagnostics.
  console.error('Sign-in or first setup is incomplete. Run the command again to retry.');
  process.exitCode = 1;
}
