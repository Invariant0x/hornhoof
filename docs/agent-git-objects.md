# Shared Git objects of agents' clones on a node

Each agent keeps its own clone of its repository in `work/agents/<agent>/<repo>`. Clones of one repository hold the same objects many times over. A node can keep those objects once, in a store per repository and access boundary, and let each clone read them through Git's `objects/info/alternates`. The code is `apps/node/src/git-objects.ts`; a turn reaches it through `runner.ts` and `prepareRepo` in `workspace.ts`.

## What a clone keeps of its own

A linked clone keeps its files, index, `HEAD`, branches, tags, configuration, hooks, stash, reflogs and every object it makes or fetches itself. Only objects the store already has are read from the store. A commit, a branch or a change of one clone never shows in another clone or in the store. Git worktrees of a clone share that clone's objects as before.

`git worktree` for all agents was rejected: worktrees of one repository share branches, configuration and locks.

## Access boundary

A store belongs to one OS user of the node, one company, the department that owns the repository and the repository's address: `work/.git-objects/<uid or node>/<companyId>/<repositoryOwnerId>/<sha256(url)>.git`. The key is the turn's `repositoryScope`, the one the test mirror uses.

- A turn without `repositoryScope`, a scope of another address, or an address with a login in it gets a plain clone.
- A clone links to the store only in a turn the server gave this repository, and only after the node's fetch into the store with that turn's token succeeded, so the host itself confirmed the access. A failed fetch gives a plain clone, and the node log says why.
- The token stays where it was: in `GIT_ASKPASS` and `HH_GIT_PASSWORD` of the git command's environment. The store has no remote, no credential helper and no token.

**Limitation.** A store is readable by every process of its OS user. The node uses one only where that user runs agents of one access boundary alone (`owner.oneBoundary` in `runner.ts`). No node sets this today:

- On a plan node every agent runs as one user. Any agent's process, with or without access, could read the store, as it can read the other agents' plain clones now. OS groups do not help: an agent of the same user can write a hook into another agent's clone or trace its process and so act with its groups.
- On the built-in node running as root each agent has a user of its own, and a store shared between them would be readable by users without access.

With `HORNHOOF_GIT_OBJECTS=shared` such a node keeps plain clones, and its log says once why. Sharing objects between agents of a plan node needs an OS user per access boundary there first, which also affects the plan's shared program sign-in. That is a separate decision.

## Updates

The node fetches the host's branches and tags into the store, with `--prune`, one fetch per store at a time: before a new clone, and at the start of a turn of a linked clone at most once an hour (`STORE_FRESH_MS`). A failed update leaves the turn going. An agent's own `git fetch` goes into its own clone, and Git does not download again what the store already has.

## How long objects live

- The store keeps every object it ever had while it exists (`gc.pruneExpire=never`, `gc.cruftPacks=true`). Its own `git gc` loses nothing, including objects of branches deleted or force-pushed on the host that a clone still stands on.
- A clone's `git gc` packs only objects the store does not have, so duplicates fetched before the store had them go then.
- The node's disk care removes a whole store only when no clone in `work/agents` (two levels down) names it in its alternates and no turn used it for 7 days (`STORE_IDLE_MS`).
- The disk report counts the stores in `workingCopies`, as they are under `work/`. A linked clone's own size drops to its own objects.

The test mirror and the one-shot call mirror stay as they are:

- **Test mirror.** It is a private cache of the node's checks, fetched by exact commit. Its test checkouts must have independent objects.
- **Call mirror.** It lives in `work/.git-mirrors` and goes after 7 days. Call clones link its objects as hard links and do not depend on it. The links break apart after the clone's first `gc`, so they would not keep long-lived agent clones small.

## Setting

`HORNHOOF_GIT_OBJECTS` in the node container's environment:

| Value | New clones | Existing clones at their next turn |
| --- | --- | --- |
| unset, `off` or anything else | plain, as before | left as they are, linked ones stay linked |
| `shared` | from the store, where the boundary allows | plain ones are linked: alternates are written, then `git repack -a -d -l` keeps only their own objects |
| `separate` | plain | linked ones get every object back: `git repack -a -d`, then without alternates `git fsck --connectivity-only` must pass, or the alternates go back and the log says why |

Unpushed work, branches and uncommitted changes stay in every case.

## Procedure for the machine's owner

Do these steps only on a node whose OS user runs agents of one access boundary, and only after the independent security check.

1. Before. For each clone, record `du -sk <clone>/.git/objects`, `git -C <clone> count-objects -vH` and `git -C <clone> fsck --connectivity-only --no-dangling`. Note uncommitted and unpushed work with `git status --short` and `git log --branches --not --remotes --oneline`.
2. Set `HORNHOOF_GIT_OBJECTS=shared` and recreate the node container. Clones link at their agents' next turns. The node log has one `Linked ./<repo> for <agent> ...` line per clone, or the reason it stayed plain.
3. After. Repeat step 1. Each linked clone has `objects/info/alternates` naming its store, `fsck` passes, and the same work is there.
4. Back. Set `HORNHOOF_GIT_OBJECTS=separate` and recreate the container. At each clone's next turn the log says `Gave ./<repo> for <agent> all its objects back` and its alternates file is gone. Check step 1 again. Once no clone links a store, disk care removes it after 7 days, or the owner removes `work/.git-objects` by hand.

Never remove a store while a clone names it in `objects/info/alternates`: that clone would lose the objects only the store has. During `separate`, a git command another process of the agent runs at that moment may briefly miss objects.
