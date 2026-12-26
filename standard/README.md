# standard: project canon

The canon version is in [`VERSION`](VERSION). Here is everything that makes a project tree uniform: the map, the generator, mechanical checks. The checks are part of `npm test` (`npm run check -- all`); silencing warnings is not allowed.

The canon is mandatory for every new project the system creates: owner decision M03, `decisions/canon-for-projects.md` in the Hornhoof repository. Generator, checks and memo take the rules from one source.

Two kinds. `project` is every new one: any language, a screen only where people need one, checked by paths (and, in TypeScript, JavaScript and Rust, also by imports and resource access). `web-server` is Hornhoof itself; the sections below describe it. A project of an earlier release is brought to the current one by `project.mjs migrate`; its own files stay.

## Tree map

```
standard/                canon: VERSION, this map, generator and template, checks
decisions/               FEATURES.md, PLAN.md, ROADMAP.md, planning/, slices/<name>/ (slice working notes)
stack/                   docker/, kit/ (installer), vite.config.mjs, bridge/ ("Bridge" build), art/ (model tools)
src/app/server/          crate app-server: main.rs, build.rs, routes and ports
src/app/web/             web client: index.html, main.tsx and screen wiring
src/app/launcher/        crate launcher: installer CLI
src/platform/core/       crate app_core
src/platform/resources/  crate hornhoof-resources
src/platform/server/     crate app-platform: documents, sessions, storage, work, owner operations, Catalog
src/platform/web/        shared client layer: api.ts, contract.ts (@contract), ui/, shell.css, public/
src/slices/<id>/        slices
```

The root holds only: `Cargo.toml`, `Cargo.lock`, `package.json`, `package-lock.json`, `tsconfig.json`, `.gitignore`, `.dockerignore`, `AGENTS.md`, `ARCHITECTURE.md`, `README.md`.

<!-- canon:begin -->
This section is generated from `standard/canon/rules.json`. After changing the rules run `node standard/memo.mjs --write`.

### Slice address and dependencies

The public ID repeats the path inside `src/slices/`. A shared scenario lives in `src/slices/shared/<name>`, a direction scenario in `src/slices/directions/<direction>/<name>`. The `id` field comes first in `feature.json`.

A direction holds any number of independent slices. A name may repeat in another direction. No nested slices, no empty directions. Keep another look of the same screen in `ui/web/looks/<look>`, make other behaviour its own slice.
Shared scenarios do not reach into directions. One direction does not depend on another. Within your own area, and from a direction into the shared part, only the public entry, contracts and the owner's declared operations are allowed.

For a slice with a screen set `"screen": true` and implement `ui/web/view.tsx`. A server scenario needs only a passport, an API and tests. Create it with `npm run feature -- add shared/report --no-screen` or with `"screen": false` in the plan.

### Tree map

Root of a `web-server` project: `project.json`, `access.json`, `Cargo.toml`, `Cargo.lock`, `package.json`, `package-lock.json`, `tsconfig.json`, `.gitignore`, `.dockerignore`, `AGENTS.md`, `ARCHITECTURE.md`, `README.md`; folders `standard`, `decisions`, `runs`, `stack`, `src`. Build products (`.git`, `node_modules`, `target`, `dist`, `.history`) are not part of the tree.

| Folder | Allowed inside |
| --- | --- |
| `src` | `app`, `platform`, `slices`, `external` |
| `src/app` | `server`, `web`, `launcher` |
| `src/platform` | `core`, `resources`, `server`, `web` |

### Slice nodes

| Node | Address | Role | Required |
| --- | --- | --- | --- |
| `feature.json` | `src/slices/<id>/feature.json` | Feature and local criteria | passport |
| `contract` | `src/slices/<id>/contract/` | Public commands, events, formats | as needed |
| `logic` | `src/slices/<id>/logic/` | Rules, permission checks and changes to own data | api.rs (Rust entry point) |
| `ui` | `src/slices/<id>/ui/<target>/` | Screens and client resources | as needed |
| `tests` | `src/slices/<id>/tests/` | Tests of behaviour, refusals and contracts | tests |

Dumping grounds are forbidden: `helpers`, `misc` in the tree and `utils`, `common`, `shared`, `util` inside a slice. In `decisions/`: Documents and sketches only; no code: it lives in src/, checks in standard/.

Secrets, keys, databases and installation data stay out of the sources: `.env`, `.env.*`, `*.pem`, `*.key`, `*.p12`, `*.pfx`, `id_rsa*`, `id_ed25519*`, `*.sqlite`, `*.sqlite3`, `*.db`; a variable template (`.env.example`, `.env.sample`, `.env.template`) is allowed only without values.

History access: `access.json` limits what the tool hands out; real separation is a separate root with separate permissions; `*` in readers means any principal, not only project members; large materials live outside the repository (ref like store:<path>, version, sha256), check with node standard/history.mjs check <root> --store <folder>.
<!-- canon:end -->

## Releases and the system check

The check a project is subject to is not edited by the agent editing the project. A canon release is an immutable system folder `<system>/canon/releases/<version>-<12 hex of hash>/` (a copy of `standard/` and `release.json`), outside any project. `node standard/release.mjs --system <system>` makes it; it issues only `qa-unapproved` and approves nothing: the system owner approves a release in the interface, the record goes to `<system>/canon/approvals/<id>.json`.

`<system>/bin/canon-check <project> --stage create|feature|merge|release` reads the pin in `project.json` (`canon: {version, release_id}`), recomputes the release hash and only then runs that release's code against the tree. The project's copy of `standard/` must match the release (an edit, a deleted script, a stub or an own exception is refused; exceptions are accepted only from the release, new projects have none). Acceptance is a record in `<system>/evidence/<project_id>/<tree>-<stage>.json`; a changed tree has no record. An unapproved release passes only with `--trial` and is recorded as `trial`, which is not acceptance. A project declares nothing about itself: pin fields other than `version` and `release_id` are refused. The repository where the canon is made is named by the system in `<system>/canon/sources.json` (`{"project_ids": [...]}`, written on the machine, like `owner.json`); it shows how its `standard/` differs from the release with the verdict line `source-diff` and its own exit code 4 (not 0); with such a difference `--verify` refuses acceptance. A change of the standard is prepared as a separate release. The container test kit: `stack/docker/canon-check/`.

The `npm run check -- clean` command has its own job. It unpacks the content of HEAD without unrecorded files and checks the tree and boundaries by the same rules. With Git present the full run includes this check. Documents must not reference files hidden by Git ignore rules.

## Slice

The public ID (`shared/<name>` or `directions/<direction>/<name>`) is the first field of `feature.json` and stays in the API, `APP_SLICE`, record keys and saves. The slice path under `src/slices/` matches the whole ID.

| Node | What is in it | When |
|---|---|---|
| `feature.json` | `id`, `title`, `acceptance`, `screen` if needed | always |
| `logic/` | all Rust of the slice: `api.rs` (mandatory), `document.rs`, `boot.rs`, `instructions.rs`, `operations.rs`, `facts.rs`, other | always (without `api.rs` the slice does not build) |
| `ui/web/` | `view.tsx` and local screen resources | with `screen: true` |
| `ui/web/index.ts` | the only public entry for `src/app/web` and other slices | if someone outside imports more than `view` |
| `contract/` | types and JSON that others read (or both sides: Rust and client) | only if there is such a thing |
| `tests/` | separate test files; inline `#[cfg(test)]` stay in place | always |

Slices import the platform through the aliases `#api`, `#controls`, `#locale` and `@contract`. Another slice only through `src/slices/<id>/ui/web/index.ts` or `contract/`, if the scope allows the dependency.

## Commands

| Command | What it does |
|---|---|
| `npm run feature -- add <id> [title]` | creates a slice at the canonical path from the `standard/template/` template |
| `npm run feature -- plan <file>` / `apply <file>` | the same for a batch of tasks; `plan` writes nothing |
| `npm run check -- <id>` | slice: boundaries, tree, data ownership, contracts, Cargo, tsc, vitest |
| `npm run check -- all` (`npm test`) | everything, including package audit, Vite build and tool tests |
| `npm run check -- canon` | only tree, data ownership and contracts |
| `npm run check -- merged <branch>` | the same checks on the result of merging `HEAD` with the branch (merge only in git objects, the working tree is not changed) |
| `npm run check -- changed [base]` / `quality [base]` | slices affected by the diff / quality audit |
| `npm run check -- iteration start\|record\|finish\|review\|gate\|status\|queue` | finite iterations (`standard/iterations.mjs`): passport, budget, stop without progress, escalation on the 3rd repeat of a root cause and the delivery gate (`HORNHOOF_ITERATION=<id>` turns on automatic control in `check`/`feature`) |
| `npm run check -- canon-skill [path] [--system <folder>]` | verifies the canon version binding, machine rules `rules.json`, decisions in force, slice owners and instructions/skill (`AGENTS.md`, `SKILL.md`) without bypassing the trusted system |

## Checks

| Module | What it checks |
|---|---|
| `tree.mjs` | root by the list; `src/` and slice nodes; mandatory `feature.json`, `logic/api.rs`, `ui/web/view.tsx`, `tests/`; no `helpers/`, `misc/`, dumping grounds in a slice, data rules in `src/app/server`, empty folders or stubs |
| `boundaries.mjs` | slice isolation (imports, `#[path]`, `include!`, symlinks, CSS), purity of `app_core`, shared layer without slice imports, another slice imported only through its public entry |
| `ownership.mjs` | a slice writes (`resource`, `commit_as`, `for_slice`, `open_private_slice`, `write_json`) only to records and paths with its own ID; it may read any. Known violations and legacy paths are in `frozen.json` |
| `canon.mjs` | combines the three checks above; `validateMerged` checks a merge result |
| `packages.mjs`, `configurations.mjs`, `quality.mjs`, `cycle.mjs`, `affected.mjs` | npm and Cargo packages, four reference builds, code quality, composition of the check cycle, affected slices |

`frozen.json`: known deviations, frozen as found, with a review date. The list only shrinks: a new violation is blocked, an entry without a matching violation is also an error.

Control samples (each must fail, the positive one must pass) are collected in `canon.test.mjs` and built in temporary copies.

## Old folders

`shared/`, `directions/`, `core/` and `infrastructure/` in the root are a tree error. The check matches `src/slices/shared/<name>/feature.json` or `src/slices/directions/<direction>/<name>/feature.json` with the `id` field. With `screen: false` the server build works without a view file. Without the field, the actual presence of a screen counts.
