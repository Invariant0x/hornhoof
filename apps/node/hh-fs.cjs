/* File work in agents' folders for a node that runs as root, done as the agents' own user: the node never follows a link
   an agent left there into its own files. It also reads the repositories checks run in, so the node never waits on what an
   agent left there. One request per line on stdin, one answer per line on stdout. */
const { closeSync, constants, cpSync, fstatSync, linkSync, lstatSync, mkdirSync, openSync, readdirSync, readFileSync, readlinkSync, readSync, renameSync, rmSync, statSync, symlinkSync, unlinkSync, writeFileSync } = require('node:fs');
const { createHash } = require('node:crypto');
const { createInterface } = require('node:readline');
const { isAbsolute, join, relative, resolve, sep } = require('node:path');

/* What stands at the path itself, a link not followed; null where nothing does, or for a code in unseen. */
function entryAt(path, unseen = ['ENOENT', 'ENOTDIR']) {
  try {
    const stat = lstatSync(path);
    return stat.isSymbolicLink() ? 'link' : stat.isDirectory() ? 'dir' : stat.isFile() ? 'file' : 'other';
  } catch (err) {
    if (err && unseen.includes(err.code)) return null;
    throw err;
  }
}

const UNREACHED = ['ENOENT', 'ENOTDIR', 'EACCES', 'EPERM', 'ELOOP', 'ENAMETOOLONG'];

/* The paths from under down to path, under left out, or null when path is not below it. */
function steps(path, under) {
  const rest = relative(under, path);
  if (rest === '..' || rest.startsWith(`..${sep}`) || isAbsolute(rest)) return null;
  const names = rest ? rest.split(sep) : [];
  return names.map((_name, i) => join(under, ...names.slice(0, i + 1)));
}

const followsNot = path => new Error(`${path} is a link, which the node does not follow.`);

/* A path as its names say, each '..' taken away by name: what is checked is what is opened, so a '..' after a link an agent
   put there never leads out of under. */
const named = path => resolve(path);

/* The open file at a path below under with no link on the way, or null when there is none; opening never waits on a pipe. */
function openBelow(asked, under) {
  const path = named(asked), way = steps(path, named(under));
  if (!way) throw new Error(`${path} is not below ${under}.`);
  const link = way.find(step => entryAt(step) === 'link');
  if (link) throw followsNot(link);
  try {
    return openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
  } catch (err) {
    if (['ENOENT', 'ENOTDIR'].includes(err.code)) return null;
    /* A link put there since it was looked at. */
    throw err.code === 'ELOOP' ? followsNot(path) : err;
  }
}

/* The bytes of a plain file below under, given to take a part at a time; false when there is no file. */
function readBelow(path, under, max, take) {
  const fd = openBelow(path, under);
  if (fd === null) return false;
  try {
    if (!fstatSync(fd).isFile()) throw new Error(`${path} is not a plain file.`);
    const part = Buffer.alloc(64 * 1024);
    /* Counted as it is read: a file may grow meanwhile. */
    for (let all = 0, got = readSync(fd, part); got > 0; got = readSync(fd, part)) {
      all += got;
      if (all > max) throw new Error(`${path} is larger than ${max} bytes.`);
      take(part.subarray(0, got));
    }
    return true;
  } finally {
    closeSync(fd);
  }
}

/* What a folder holds but .git and node_modules, each with its kind; a link is neither a file nor a folder here. */
const held = folder => readdirSync(folder, { withFileTypes: true }).filter(entry => entry.name !== '.git' && entry.name !== 'node_modules')
  .map(entry => ({ path: join(folder, entry.name), kind: entry.isDirectory() ? 'dir' : entry.isFile() ? 'file' : 'other' }));

/* The plain files at or below a path below under; none behind a link or outside under. */
function listBelow(asked, under, max) {
  const path = named(asked), way = steps(path, named(under));
  if (!way || way.some(step => entryAt(step, UNREACHED) === 'link')) return [];
  const found = [], next = [{ path, kind: entryAt(path, UNREACHED) }];
  let seen = 0;
  while (next.length) {
    const at = next.pop();
    if (at.kind === 'file') found.push(at.path);
    if (at.kind !== 'dir') continue;
    const inside = held(at.path);
    seen += inside.length;
    if (seen > max) throw new Error(`${path} holds more than ${max} files and folders.`);
    next.push(...inside);
  }
  return found;
}

const OPS = {
  /* What stands at the path itself, null also where this user cannot reach. */
  reach: ({ path }) => entryAt(path, UNREACHED),
  files: ({ path, under, max }) => listBelow(path, under, max),
  readWithin: ({ path, under, max }) => {
    const parts = [];
    return readBelow(path, under, max, part => parts.push(Buffer.from(part))) ? Buffer.concat(parts).toString('utf8') : null;
  },
  /* Each file's SHA-256, and no more than budget bytes of them all: a build's inputs are read whole, so many files each
     within max are not read for hours (#2242). */
  digests: ({ paths, under, max, budget }) => {
    let left = typeof budget === 'number' ? budget : Infinity;
    return paths.map(path => {
      const hash = createHash('sha256');
      const read = readBelow(path, under, max, part => {
        left -= part.length;
        if (left < 0) throw new Error(`The files read below ${under} are larger than ${budget} bytes together.`);
        hash.update(part);
      });
      if (!read) throw new Error(`${path} is gone.`);
      return hash.digest('hex');
    });
  },
  mkdir: ({ path }) => void mkdirSync(path, { recursive: true }),
  read: ({ path }) => {
    try {
      return readFileSync(path, 'utf8');
    } catch (err) {
      if (err && err.code === 'ENOENT') return null;
      throw err;
    }
  },
  /* What is at the path as this user sees it, links followed: a file, a folder, or nothing it can reach. */
  kind: ({ path }) => {
    try {
      return statSync(path).isDirectory() ? 'dir' : 'file';
    } catch {
      return null;
    }
  },
  /* What stands at the path itself, a link not followed: a plain file, a folder, a link, anything else, or nothing. */
  entry: ({ path }) => entryAt(path),
  /* A plain file at the path itself: never through a link, and never waiting on a pipe or a device. */
  readPlain: ({ path }) => {
    let fd;
    try {
      fd = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
    } catch (err) {
      if (err && err.code === 'ENOENT') return null;
      if (err && err.code === 'ELOOP') throw new Error(`${path} is a link, not a plain file.`);
      throw err;
    }
    try {
      if (!fstatSync(fd).isFile()) throw new Error(`${path} is not a plain file.`);
      return readFileSync(fd, 'utf8');
    } finally {
      closeSync(fd);
    }
  },
  /* Written whole and moved into place, so a program reading it at the same moment sees the old file or the new one. */
  write: ({ path, data }) => {
    const temp = `${path}.hh-${process.pid}`;
    writeFileSync(temp, data, { mode: 0o600 });
    renameSync(temp, path);
  },
  /* A link goes, not what it points at. */
  remove: ({ path }) => void rmSync(path, { recursive: true, force: true }),
  /* From a folder of the node's own, such as one in the image, with its files' modes. */
  copy: ({ path, from }) => {
    if (typeof from !== 'string') throw new Error('copy needs from.');
    cpSync(from, path, { recursive: true });
  },
  /* Whole, its links as they are, and never over anything already there, a link that leads nowhere included. A file or a
     link gets its new name in one step that fails when the name is taken; a folder can only ever be moved over an empty one. */
  move: ({ path, from }) => {
    if (typeof from !== 'string') throw new Error('move needs from.');
    const taken = () => new Error(`${path} is there already, so nothing was moved over it.`);
    try {
      const stat = lstatSync(from);
      if (stat.isDirectory()) {
        let there = true;
        try {
          lstatSync(path);
        } catch (err) {
          if (!err || !['ENOENT', 'ENOTDIR'].includes(err.code)) throw err;
          there = false;
        }
        if (there) throw taken();
        renameSync(from, path);
        return;
      }
      if (stat.isSymbolicLink()) symlinkSync(readlinkSync(from), path);
      else linkSync(from, path);
    } catch (err) {
      if (err && ['EEXIST', 'ENOTEMPTY'].includes(err.code)) throw taken();
      throw err;
    }
    unlinkSync(from);
  },
};

/* Run as the helper; a test loads the file for its work alone. */
if (require.main === module) createInterface({ input: process.stdin }).on('line', line => {
  let msg;
  try {
    msg = JSON.parse(line);
  } catch {
    return;
  }
  let reply;
  try {
    if (!Object.hasOwn(OPS, msg.op) || typeof msg.path !== 'string') throw new Error(`Unknown request ${msg.op}.`);
    reply = { id: msg.id, ok: true, data: OPS[msg.op](msg) ?? null };
  } catch (err) {
    reply = { id: msg.id, ok: false, error: String((err && err.message) || err) };
  }
  process.stdout.write(JSON.stringify(reply) + '\n');
});

module.exports = { OPS };
