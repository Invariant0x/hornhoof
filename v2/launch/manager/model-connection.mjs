// This module runs in the same isolated sign-in container as the personal plans.
import {readFile,writeFile} from 'node:fs/promises';
import {createInterface} from 'node:readline/promises';

export function modelAddress(value, local) {
  const url = new URL(value);
  if (url.username || url.password || url.search || url.hash ||
      !(url.protocol === 'https:' || (local && url.protocol === 'http:'))) {
    throw new Error('Enter an HTTPS base URL without credentials or a query. Local servers also support HTTP.');
  }
  if (local && ['localhost','127.0.0.1','[::1]'].includes(url.hostname)) url.hostname = 'host.docker.internal';
  return url.href.replace(/\/+$/,'');
}

export async function verifyModel({baseUrl,protocol,model,key}) {
  const anthropic = protocol === 'anthropic';
  const headers = {'Content-Type':'application/json'};
  if (anthropic) headers['anthropic-version'] = '2023-06-01';
  if (key) headers[anthropic ? 'x-api-key' : 'Authorization'] = anthropic ? key : 'Bearer ' + key;
  const body = {model,max_tokens:16,messages:[{role:'user',content:'Reply OK.'}]};
  const res = await fetch(baseUrl + (anthropic ? '/v1/messages' : '/chat/completions'),{
    method:'POST',headers,body:JSON.stringify(body),redirect:'error',signal:AbortSignal.timeout(90000),
  });
  if (!res.ok) {
    await res.body?.cancel();
    throw new Error('The model endpoint returned HTTP ' + res.status + '. Check the address, model and key.');
  }
  const chunks = [];
  let bytes = 0;
  for await (const chunk of res.body) {
    bytes += chunk.length;
    if (bytes > 131072) throw new Error('The model response was too large.');
    chunks.push(chunk);
  }
  const answer = JSON.parse(Buffer.concat(chunks).toString());
  const text = anthropic ? answer.content?.find(p => p.type === 'text')?.text : answer.choices?.[0]?.message?.content;
  if (typeof text !== 'string' || !text.trim()) throw new Error('The endpoint did not return a model reply.');
}

export async function configureModel(local, io) {
  const path = '/data/home/model-connection.json';
  let profile;
  try { profile = JSON.parse(await readFile(path,'utf8')); }
  catch (e) { if (e.code !== 'ENOENT') throw e; }
  if (!profile) {
    const {askHidden} = await import('/app/apps/node/dist/providers/process.js');
    const {apiEndpoint} = await import('/app/packages/protocol/dist/providers.js');
    const rl = createInterface(io);
    try {
      const dialect = (await rl.question('Protocol: 1. OpenAI Chat Completions  2. Anthropic Messages [1]: ')).trim() || '1';
      if (!['1','2'].includes(dialect)) throw new Error('Choose protocol 1 or 2.');
      const protocol = dialect === '2' ? 'anthropic' : 'openai';
      const suggested = local ? (protocol === 'openai' ? 'http://localhost:11434/v1' : '') : apiEndpoint('openrouter',{protocol}).baseUrl;
      const entered = (await rl.question('Model API base URL' + (suggested ? ' [' + suggested + ']' : '') + ': ')).trim();
      const baseUrl = modelAddress(entered || suggested, local);
      const model = (await rl.question('Model ID: ')).trim();
      if (!model || model.length > 256) throw new Error('Enter the model ID provided by your server.');
      profile = {baseUrl,protocol,model};
    } finally { rl.close(); }
    profile.key = await askHidden(io, local ? 'API key (Enter if none): ' : 'API key: ');
    if (!local && !profile.key) throw new Error('An API key is required.');
  }
  console.log('Checking a short model reply...');
  await verifyModel(profile);
  await writeFile(path,JSON.stringify(profile),{mode:0o600});
}

if (['custom_api','local_model'].includes(process.argv[1])) {
  try {
    await configureModel(process.argv[1] === 'local_model',{input:process.stdin,output:process.stdout});
  } catch (e) {
    console.error(e instanceof SyntaxError ? 'Invalid model response.' : e.message);
    process.exitCode = 1;
  } finally { process.stdin.pause(); }
}
