// Runs inside the disposable Hornhoof node. The manager persists only a verified login.
import {adapterFor} from '/app/apps/node/dist/providers/index.js';
import {mkdirSync} from 'node:fs';

const home = '/data/home', tools = '/data/tools';
mkdirSync(home,{recursive:true,mode:0o700});
mkdirSync(tools,{recursive:true,mode:0o700});
const adapter = adapterFor(process.argv[1],{home,tools});
const io = {input:process.stdin,output:process.stdout,urlFile:'/tmp/hornhoof-login-url'};
let stage = 'Preparing the provider program';
try {
  console.log(stage + '...');
  await adapter.install();
  stage = 'Provider sign-in';
  if (!await adapter.loggedIn()) await adapter.login(io);
  stage = 'First-time setup';
  if (await adapter.setupNeeded?.()) await adapter.setup(io);
  if (!await adapter.loggedIn() || await adapter.setupNeeded?.()) throw Error();
  stage = 'Checking a short model reply';
  console.log(stage + '...');
  const reply = await adapter.oneCall({prompt:'Reply OK.',workDir:'/tmp',timeoutMs:90000,
    sessionId:null,model:null,secret:null,tools:null,instructions:null});
  if (!reply.ok || !reply.result?.trim()) throw Error();
} catch {
  // Provider output can contain authentication data.
  console.error(stage + ' did not finish. Check account access and retry.');
  process.exitCode = 1;
} finally { process.stdin.pause(); }
