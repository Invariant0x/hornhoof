#!/usr/bin/env node
// hh-attach FILE...: sends pictures from an agent's turn to Hornhoof and prints "FILE ID" for each, to pass the ids to
// ask_person. hh-attach --task 12 FILE... puts files of any kind on task 12 under their own names instead, for people to
// download on the task card and for any agent of the company to download with hh-fetch. hh-attach --chat FILE... attaches
// files to the agent's current chat reply (and Telegram reply when the turn answers Telegram); --task 12 and --chat may be
// given together. The node puts the address and the turn's token into HH_ATTACH_URL and HH_ATTACH_PASS for each turn.
'use strict';
const { readFileSync } = require('node:fs');
const { basename } = require('node:path');

const USAGE =
  'Usage: hh-attach FILE... (PNG, JPEG or WebP, up to 3 MB each), hh-attach --task 12 FILE..., hh-attach --chat FILE..., or hh-attach --task 12 --chat FILE... (any file, up to 50 MB each)';

function isFlagOption(val) {
  return val ? val.startsWith('--') : true;
}

function takeTaskOption(args, state) {
  state.task = args[state.i + 1];
  state.bad = isFlagOption(state.task);
  state.i += 2;
  return !state.bad;
}

function takeChatOption(state) {
  state.chat = true;
  state.i += 1;
  return true;
}

function stepTaskIfMatch(args, state) {
  return args[state.i] === '--task' ? takeTaskOption(args, state) : false;
}

function stepArg(args, state) {
  return args[state.i] === '--chat' ? takeChatOption(state) : stepTaskIfMatch(args, state);
}

function stepWhileInBounds(args, state) {
  return state.i < args.length ? stepArg(args, state) : false;
}

function sliceFiles(args, state) {
  return state.bad ? [] : args.slice(state.i);
}

function finishParsedArgs(args, state) {
  const files = sliceFiles(args, state);
  return files.length ? { task: state.task, chat: state.chat, files } : null;
}

function parseArgs(args) {
  const state = { task: undefined, chat: false, i: 0, bad: false };
  while (stepWhileInBounds(args, state)) {
    /* advance options */
  }
  return finishParsedArgs(args, state);
}

function setTaskParam(query, task) {
  if (task) query.set('task', task.replace(/^#/, ''));
}

function setChatParam(query, chat) {
  if (chat) query.set('chat', '1');
}

function setNameIfNeeded(query, file) {
  if (query.size) query.set('name', basename(file));
}

function attachQuery(task, chat, file) {
  const query = new URLSearchParams();
  setTaskParam(query, task);
  setChatParam(query, chat);
  setNameIfNeeded(query, file);
  return query;
}

async function main() {
  const url = process.env.HH_ATTACH_URL;
  const pass = process.env.HH_ATTACH_PASS;
  const parsed = parseArgs(process.argv.slice(2));
  if (!url || !pass) throw new Error('hh-attach works only inside a Hornhoof turn.');
  if (!parsed) throw new Error(USAGE);
  const { task, chat, files } = parsed;
  for (const file of files) {
    let bytes;
    try {
      bytes = readFileSync(file);
    } catch {
      throw new Error(`Cannot read ${file}.`);
    }
    const query = attachQuery(task, chat, file);
    const to = query.size ? `${url}?${query}` : url;
    const res = await fetch(to, { method: 'POST', headers: { authorization: `Bearer ${pass}`, 'content-type': 'application/octet-stream' }, body: bytes });
    const body = await res.json().catch(() => ({}));
    if (!res.ok || !body.id) throw new Error(`${file}: ${(body.error && body.error.message) || `Hornhoof answered ${res.status}.`}`);
    process.stdout.write(`${file} ${body.id}\n`);
  }
}

if (require.main === module) {
  main().catch(err => {
    process.stderr.write(`${err.message}\n`);
    process.exit(1);
  });
}
module.exports = { parseArgs, attachQuery, main };
