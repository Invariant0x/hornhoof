# The canon for new projects

Binding for every new project the system creates (interface, CLI or agents' command): software in any language and technology (the agents choose), a screen only where people need one, and projects without code (marketing, sales, research). Only the owner changes it or allows a deviation. No release is approved yet; only `qa-unapproved` releases exist.

## Before and during work

- Read the canon version, rules and project contents. Name the owner of the change and the path. First see whether something existing can be extended, simplified or removed.
- Agree the result and plan when behaviour changes; then use the one generator and show the diff and check results. A refusal names file, rule and expected place.
- Create: `node standard/project.mjs create` with a trusted system directory and release id. A project is checked by the release it is pinned to; when the system no longer has it, `migrate` brings `standard/`, the pin and the kind to the current one and leaves the project's own files.
- No trade pages or buttons; no folder nobody uses. Nothing here starts real mailings, publications or moves of client data. The lead proposes a repository, the owner decides; none is created in the owner's name.

## Git

For all projects, with code or without. These are words for the team; the program enforces none of them.

1. No repository, no work: the lead (first officer) first proposes one or names an existing one. Until there is a remote, work in local Git and press for a remote.
2. Each performer has a branch; the lead decides how branches are split.
3. A task is finished when its result (code, texts, tables, decisions) is pushed; what is in the branch is what gets accepted. No keys or other people's personal data; large material by link.
4. The duty officer merges accepted branches, deletes merged ones and builds versions. Unaccepted or unfinished work is not deleted.
5. The team decides how and in what order to merge.

## Where a file goes

| Purpose | The only place |
| --- | --- |
| Decisions, approved sketches, plan and change history | decisions/ |
| Canon version, templates, checks and their tests | standard/ |
| Build settings, packaging, tools of a target | stack/<target>/ or where the stack requires |
| Start, routing, dependency assembly | src/app/<target>/ |
| Reusable technical mechanisms | src/platform/ |
| Imported external contract, read only | src/external/<slice>/ |
| A function and its local criteria | src/slices/<id>/feature.json |
| Public commands, events, formats | src/slices/<id>/contract/ |
| Rules, permission checks, changes of own data | src/slices/<id>/logic/ |
| Screens and client resources | src/slices/<id>/ui/<target>/ |
| Checks of behaviour, refusals, contracts | src/slices/<id>/tests/ |

The root holds only the approved entry documents and files the technology requires. No ui or empty view.tsx without a screen, no fake API for a standalone client. Build caches, data and secrets are not sources.

**Checked by path, in every language.** The root holds `standard/`, `decisions/`, `runs/`, `stack/`, `src/` and the files the project and its technology need; what git ignores is not part of the tree, and a technology that wants a folder of its own is pointed into `stack/` by its setting. A slice is `feature.json`, `contract/`, `logic/`, `ui/<client>/` if there is a screen, and `tests/`; only `feature.json` is required, a folder comes with its first file; a slice with `logic/` or `ui/` has a test (`tests/`, `test_*`, `*_test.*`, `*.test.*`, `*.spec.*`, `*Test.*`, `*Tests.*`, `*.t.sol`, or a Rust file with its own tests). It reaches a neighbour only through the neighbour's `contract/`: a path into its other folders is refused. In TypeScript, JavaScript and Rust the check also reads imports, cycles, raw access to files and settings, and copied code; in other languages it says nothing about them.

The sections on calls between slices and on builds below are about Hornhoof itself (kind `web-server`).

## Calls between slices

- `contract/operations.json` lists an operation's allowed callers by full slice ID in `callers`; `serviceActors` binds a technical call to a service account. Rights come from the access the host issued, never from an ID the client sends.
- `operations::call` for an ordinary result, `operations::open` with `"returns": "dir"` for an issued directory. The server checks the actual caller on every call (also when the name is a variable), then the data owner checks the user. An error or revoked access stops the issue. One operation's permission can be revoked alone.

## Builds

The generator takes manifests, contracts and sources from the chosen tree. A shared-cache build and a clean build register the same operations, resources and routes, and nothing absent from that version. Prove it with two versions in one build directory (the second adds a `returns: "dir"` handler with older file dates; the first removes it again; a wrong caller is refused); compiling alone proves nothing. On a tree change isolate or rebuild all project packages and build scripts (third-party cache may stay); a lock covers both cleaning and compiling a shared directory. Rust under Docker: [example](app-web/verification.md).

## Acceptance conditions

- **A1 Data access.** The platform gives each slice narrow access to files, settings and database, assigned by the host; test implementations only in tests. Refused: a direct DB connection, raw file writes or process variables, another root or a test object in an ordinary build. Static checks add to run-time limits, they do not replace them.
- **A2 Clean copy.** Links and structure hold in an unpacked Git tree; a settings template holds no real values.
- **A3 Reuse.** A shared mechanism has one public entry in the platform; one scenario's rule is called through its contract. New copies of executable blocks are refused, also when one branch changes both sides.
- **A4 Version.** The generator checks the release before writing; the external system checks the standards directory and the project's pin before confirming (a kept id with changed scripts fails).
- **A5 Consistency.** `standard/canon/rules.json` is the one source of paths, roles, dependencies, data owners, access lists, thresholds (listed in `ARCHITECTURE.md`); generator, check and memo come from it, hand copies are errors.
- These hold for a standalone repository and for several projects in one; a project without code keeps the release, link and decision requirements. Each new check shows a forbidden and an allowed example; a new version is tried without production approval.

## The standard and its check

- A project pins the version and id of an immutable release. The system checks it against a trusted copy outside the editable folder: before confirming creation, on adding a function, on the merged result before merge, and before release. Proof is bound to the exact tree and rules version; a changed tree is checked again.
- Whoever edits a project cannot change the control, swap its version or approve their own change. No switch turns it off: editing local AGENTS.md, deleting or stubbing a script, local exceptions, a swapped report, an unknown version all fail. New projects inherit no old exceptions. The guarantee covers acceptance and release inside the system, not an outside machine's files.
- A matching path does not prove correct behaviour; run-time write limits are checked by examples.
- Only the owner changes the standard, by a separate approved release with compatibility check and migration plan.

**Approving a canon rule.** Only the owner of the whole system, in the interface; not the administrator, not a project's owner (the captain), not an agent. System owner identity is stored outside any project. The screen shows the exact revision (version, id, hash), changes against the one in force and consequences (affected projects, new errors, migration). The server refuses everyone else, forged local confirmations, a swapped or outdated revision; cancel changes nothing, repeating is idempotent. Record and history live in system storage; a link in `decisions/` has no force. It approves a rule, it is not a release in the captain's name.

**Limit of the check.** QA runs system and agents under one Unix user, so it is not a real boundary, and reports say so. The application's boundary is a separate process or service whose store the performer cannot write (file permissions alone do not count). The owner verifies it in disposable Docker containers: performer sees only the working folder, checker reads the reference read-only, no secrets or Docker socket: `stack/docker/canon-check/`.

## History of every project

Each project has a permanent `project_id`, title, responsible person and root: `projects/<project_id>/` in a shared repository, the repository root in its own. Paths are not identifiers. Different confidentiality needs separate access rights, not folders in one Git.

```text
<root>/
├── README.md      goal, owner, state, how to continue
├── AGENTS.md      what to read first and where to keep the outcome
├── standard/      pinned common base
├── decisions/     decisions with reasons and replacement history
├── runs/<id>/     README.md (task, decisions, performers, state, next step), inputs/, drafts/, approved/, results/
├── src/           only with own code
└── stack/         only with a technical build
```

A run copies no program, rules or library; fields of work differ by skills and content, not by tree.

- At the start check project and access, read decisions in force and the last related work. Search uses an index rebuildable from permitted sources; without access neither material nor titles are disclosed.
- A significant decision keeps ID, reason, options, approver, time, version, affected runs; a new one links to the replaced one. Approved material is never replaced without history.
- A run records goal, performer, decisions used, skill and source versions, method, evidence, what worked and where to continue, failed attempts too. An external action with unknown outcome is reconciled before repeating.
- `project_id` / `run_id` / `artifact_id` and exact versions survive a move between repositories; keep commit origin; update a changed address centrally. Shared material has one owner; a copy is only a versioned snapshot naming its source.
- Git holds permitted documents, rules and results. Keys and passwords go to the access store; client bases, recordings, addressees and sensitive files to protected storage; large material by versioned link with checkable identifier. Check availability, backup and restore of the material itself; retention and deletion are tracked separately.

## Proof required of the generator and history

- From scratch and in isolation: a contract in Solidity, a command in Go and a service on Node, none with a screen; then development, marketing and sales projects, in a shared repository and in separate ones; regeneration creates nothing extra. A tree check is not a native build or device test: mark those unverified.
- On copies: foreign path, link outside, import alias, foreign data write, double ownership, bypassed interface, empty file, code in documents, sabotaged checks, two correct branches conflicting together. Good passes, each bad stops for its own reason.
- Two permitted marketing runs without real sends, one decision changed: a new agent without chat history finds both revisions by project ID, explains the change, restores material and the point to continue; a rejected draft did not become approved. Moved to a separate Git, links, rights, history and a from-scratch index hold; refused access, a lost external file, backup and restore are checked, and lost access is not a restore. The interface shows what was done and why without reading commits.
- Accepted only by an independent check of the same version, with proof, version and register of exceptions.
