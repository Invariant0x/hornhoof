#!/usr/bin/env node
// hh-xlsx INPUT OUTPUT.(xlsx|csv): builds a genuine .xlsx workbook or UTF-8 .csv table from JSON (array of objects,
// array of rows, or { sheets: [...] }), CSV or TSV, or "-" for stdin, using only built-in Node runtime libraries.
'use strict';
const { existsSync } = require('node:fs');
const { join } = require('node:path');
const { pathToFileURL } = require('node:url');

function readStdin() {
  return new Promise((resolve, reject) => {
    let text = '';
    process.stdin.setEncoding('utf8');
    process.stdin.on('data', chunk => {
      text += chunk;
    });
    process.stdin.on('end', () => resolve(text));
    process.stdin.on('error', reject);
  });
}

function resolveModulePath() {
  return existsSync('/app/apps/node/dist/spreadsheet.js')
    ? '/app/apps/node/dist/spreadsheet.js'
    : join(__dirname, 'dist', 'spreadsheet.js');
}

function stdinFor(firstArg) {
  return firstArg === '-' ? readStdin() : Promise.resolve(undefined);
}

async function main(args = process.argv.slice(2)) {
  const { runSpreadsheetCli } = await import(pathToFileURL(resolveModulePath()).href);
  const { out } = await runSpreadsheetCli(args, await stdinFor(args[0]));
  process.stdout.write(`${out}\n`);
}

function fail(err) {
  process.stderr.write(`${err instanceof Error ? err.message : String(err)}\n`);
  process.exit(1);
}

if (require.main === module) main().catch(fail);
module.exports = { main, resolveModulePath };
