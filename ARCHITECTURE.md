# Plan and decisions

The architecture lets several performers change finished scenarios independently. The application is a core, shared scenarios, pluggable directions and infrastructure.

1. Fix four boundaries and slice addresses (only directory names taken from Hornhoof v2/launch).
2. Connect slices by path convention. Build one executable and separately loaded screens.
3. Break a task into small results with acceptance criteria; from slice descriptions get queues of parallel tasks, directories and check commands.
4. Check isolation by breaking a neighbour slice; at integration check the whole set, HTTP and the client build.

## Boundaries

| Directory | Responsibility | Dependencies |
| --- | --- | --- |
| src/platform/core | Rust types and invariants shared by several scenarios; data of words that both the server and the client build read (`said.json`) | Standard library |
| src/platform/server | Crate app-platform: documents, sessions, storage, background work, calling owners' operations by `Catalog`. Names no slices | core, third-party server libraries |
| src/platform/web | React shell, screen contract, application-wide elements | Own code, core on the server |
| src/slices | Slices: application scenarios (`shared/<name>`) and pluggable directions (`directions/<direction>/<name>`) | Own code, core and screen contract |
| src/app, stack, standard | Axum, web client, build, architecture tests and development tools | Assembles the parts |

One user result takes one directory holding description, Rust and tests; slices with a screen add the interface. As it grows, pure rules may move to a local model.rs, with storage adapter and migrations beside. A slice owns its records and changes no others' tables. For the current single-process Rust installation data is serialised into closed files of a local volume; a project document is written through a temporary file and atomic rename. Several server processes would need storage-level locking or a transactional DB.

There are no registration files. `Cargo.toml` sets the workspace packages. The server build script creates in OUT_DIR a separate scope for each logic/api.rs; filtering before compilation lets work go on with a broken neighbour. Adding a slice does not change Cargo.lock. The price is a common set of server dependencies and recompiling its own code when the filter changes; if load grows, measure cargo build --timings and split off heavy independent libraries. New dependencies and contract changes go separately before consumers.

The server serves `/api/features` for the universal catalog. In version 0.3 the entry `index.html` opens access through `src/app/web/main.tsx` and loads the bridge composition after sign-in; the standalone preview uses it too. The screen contract is `src/platform/web/contract.ts`. Access to a neighbour: only public entries and operations in the allowed direction. A joint operation starts with a shared contract and its tests. Dependencies in a plan set work order, they do not permit imports. Each direction holds trusted code with its own addresses inside the application; untrusted third-party code needs a separate runtime.

## Version 0.3.3 layout

- Slices own interfaces, rules and local checks. Files in `src/app/web` connect them by properties and events. The first meeting interface, task forms and plan acceptance do not depend on the 3D scene.
- `src/platform/web/ui/controls.tsx` has button, labelled field, tag, notice and app mark, imported as `#controls`. Client `#api` calls only local application routes. `@contract` types hold no domain rules. New behaviour changes the contract first, then consumers in separate worktrees.
- The Cargo builder finds `logic/api.rs` per directory and also `logic/document.rs`, `logic/boot.rs`, `logic/instructions.rs` if present. `save` in a slice checks the transition from old to new value, user rights and accruals. The server provides route `/state` and allows several such changes as one operation. No hand-kept registration list.
- On plan acceptance `POST /api/project` validates roster, tasks and summary before writing. Later edits compare the revision of the particular slice; on conflict the server returns 409, the client drops deferred edits of the old generation and rereads. `GET /api/project?since=N` gets 204 if nothing changed.
- A one-time accrual for a finished task keeps a scope key and task ID; changing a subgoal keeps the key. Ordering a room and charging its price are checked in one transaction. The server accepts no new accruals for simulation; historical records stay valid for built ships.
- The first local account owns the installation. Slice `membership` keeps team data apart from the project snapshot. An invitation lasts a day, a sign-in link ten minutes; codes are single use. A local start opens the owner's session. A mail change is confirmed by a link to the new address; mail delivery is optional. See [one-time link advice](https://cheatsheetseries.owasp.org/cheatsheets/Forgot_Password_Cheat_Sheet.html) and [sending via Resend](https://resend.com/docs/api-reference/emails/send-email).
- `src/platform/web/ui` holds `#controls` and language choice `#locale`. Dictionaries belong to slices. Localisation changes the interface and keeps people's names, proper names, task wording and record keys.
- Slice `machines` connects computers: a person takes a code for their computer (24 hours, single use, only its fingerprint stored), then the computer calls the server itself. `machine/1` messages are signed Ed25519, replays refused. The external gateway opens only POST `/api/shared/machines/inbound`; an ordinary browser session gives no access to it. The machines door in the owner's chosen network is closed until opened. A model for an agent on another computer is called through the platform port `ports` on that machine's behalf (`Caller::Delegated`).
- The shell passes `first-officer` a function calling a particular subscription. The model's answer passes schema check; local code creates ids and assignments; the shell commits the accepted roster, tasks and summary in one transaction. Slice `assignments` checks the subgoal tree, an agent's work result and single reward.
- Project keys and passwords lie encrypted in the vault (`shared/vault`). An agent takes the key it needs itself; the log records which agent took which key and why.
- The project gets a permanent address at the first need (an invitation, adding a computer, the address card); one used only on its own computer has none. When the site name changes, machine clients keep using the original address. `public-link` sets up frpc to a separate listener on the loopback interface, which checks address, session context and rights. TLS of that address ends on the ship (`app_platform::public_tls`): the relay carries the bytes unread, the certificate is proved by tls-alpn-01 and kept sealed by the slice; there is no readable way. A captain signed in with their own session stays captain from anywhere: computer, phone or external link. Others get at the external address only what a slice declared. Only first setup, the local browser's auto sign-in and the owner's link from a local start belong to the computer itself. The binding key is encrypted apart from the deployment key. For your own reverse proxy set `APP_PUBLIC_URL` with HTTPS and `APP_PUBLIC_PORT` in the same network environment. Never point a proxy at the admin port.
- Shared task and ship state updates by short requests. Character positions and animations are simulated locally, one owner starts construction. This version gives no frame-level synchronous play.

## Version 0.3.3 integration

- Each user scenario has its directory and local rules. `src/app/web` connects ready components by parameters and handlers. `src/platform/web/ui` holds shared elements, localisation and frame geometry. Of another slice only the public entry `ui/web/index`, `contract/` and declared owner operations are accessible; internal files, CSS and storage are closed.
- Server logic is Rust. The previous version is the reference of behaviour and checks; Rust handlers never call its server. Provider clients handle authorisation and models. API and local models go through OpenCode.
- Access to a second computer is limited to issued profiles. The server sets the internal mark `app_core::access::Delegated` on an allowed call. A remote member choosing or adding a profile keeps the owner's settings. A client cannot set the mark by header.
- The rules of a turn (whether a model may be asked again) are the compiled AICore module in `src/platform/server/aicore`, read only; its sources are not here. `app_platform::turn_rules` runs it, and any failure of it means nothing is sent.
- `shared/inbox` keeps the queue and acknowledgements. Hidden instructions are bound to request id and addressee and are not swapped on matching text. Personal talks, discussions, instructions and processing results are stored apart. An agent takes one turn at a time on each of three lines, each with its own client: what people write, what colleagues, the board and the ship write, and the work of a task in its copy. The first two work in one folder, so a person waits for nobody but a person.
- `shared/schedules` plans orders on the server. `shared/operations` checks employees and services. `shared/control` spreads the common stop. The server-side lock protects the start; browser animation shows the result.
- At integration the check on GitHub (a `check/**` branch) checks composition, isolation, Rust and client scenarios; host, build, lint and browser work apart. Changes of message format, shared components and server routes need the affected scenarios rechecked.

## Project compatibility

The common application uses area `shared`; game scenarios are in `directions/ship`. Names are unique within an area and may repeat across areas. The host connects screens and passes data through public contracts. User documents keep their content. Opening an old project the platform maps record and receipt keys to current IDs; if different generations of one key are stored at once, writing stops with a conflict message.

The new state file has priority. For hull and routine the old file is read through the platform only while the current one does not exist; a parse error of the current file is returned as an error. The platform checks the owner on read and write. Ark time is computed by the clock owner. The exclusion list for new records is empty.

## Canon of new projects

The Hornhoof tree (`decisions`, `standard`, `stack`, `src/app`, `src/platform`, `src/slices`) is the canon of every new project the system creates: the owner's decision M03 of 17 December 2026, [decisions/canon-for-projects.md](decisions/canon-for-projects.md). Several clients use branches `src/app/<target>`; the shared engine is `src/platform/engine`, slice interfaces `ui/<target>` or once in `ui/shared`. A project without code has only `decisions/` and `runs/`. Generator, check and memo work from one rules version, and the check runs from a trusted copy outside the working folder. Implemented as the P4 extension after M02.

<!-- canon:begin -->
This section is generated from `standard/canon/rules.json`. After changing the rules run `node standard/memo.mjs --write`.

### Slice address and dependencies

The public ID repeats the path inside `src/slices/`. A shared scenario lives in `src/slices/shared/<name>`, a direction scenario in `src/slices/directions/<direction>/<name>`. The `id` field comes first in `feature.json`.

A direction holds any number of independent slices. A name may repeat in another direction. No nested slices, no empty directions. Keep another look of the same screen in `ui/web/looks/<look>`, make other behaviour its own slice.
Shared scenarios do not reach into directions. One direction does not depend on another. Within your own area, and from a direction into the shared part, only the public entry, contracts and the owner's declared operations are allowed.

For a slice with a screen set `"screen": true` and implement `ui/web/view.tsx`. A server scenario needs only a passport, an API and tests. Create it with `npm run feature -- add shared/report --no-screen` or with `"screen": false` in the plan.

### Shared technical code

A mechanism for several scenarios belongs to a technical module in src/platform. Its public entry is declared in the access rules. Domain conditions stay with the scenario's owner.
Repeated executable code between slices, or between a slice and the platform, blocks handing in. The check looks for matches of at least 40 tokens over 8 lines. When checking changes, the presence of both copies in the base is taken into account.
The file length limit is 400 lines, for a test file 600. For a function it is 80 lines, for a test function 120. The complexity and nesting limits are 15 and 4. Exceeding them requires a look in review and is printed as a warning.

### Resource access

The host hands a slice its own resources. The platform connects the database and accesses files and environment variables. Do not give a slice a raw connection, the path to the whole storage or the full set of settings. Test implementations are forbidden in production code.
Before handing in, check correct access and refusal for another slice. Compare the sources with the release using the external canon-check command. Launch materials and instructions must open from a clean Git copy.

### Slice boundaries

- Available only to the platform and the application: `sessions`, `catalog`, `runtime`, `resources`.
- A slice reaches another slice only through `ui/web/index` and `contract/` (types through `export type`).
- Common client aliases: `#controls`, `#locale`, `#api`, `#graphics`, `#storage` and `@contract`; others are forbidden.
- A slice takes the server platform by crate path: any module except the internal ones and `system` (open only to slice `shared/canon-approval`); the application (`crate::`) is not available to a slice.
- In `contract/operations.json` every operation has a non-empty `callers` list of full IDs. For a service call give `serviceActors`. The server checks the calling slice's grant and the user's rights on every call. A `returns` answer of `dir` is available only through `operations::open`.
- Slices form no cycle: an edge is an import of another slice's public entry or a call of its operation (`operations::call`, declared in the owner's `contract/operations.json`). Imports of `contract/` only and reads of others' records (`read_records`) are not edges: the canon does not see a cycle through record reads.
- Only the owner writes data: `resource`, `commit_as`, `for_slice`, `open_private_slice` take a key equal to the public ID of the authoring slice; file writes (`write_json`, `write_json_with_writer`) go only through a `SliceStore` bound to the owner (canonical paths are derived from the slice ID, platform service files are forbidden).
The full ID is mandatory in operation names, build commands and public references to a slice.
<!-- canon:end -->

## Basis of decisions

- [Cargo workspaces](https://doc.rust-lang.org/cargo/reference/workspaces.html) and [test package selection](https://doc.rust-lang.org/cargo/commands/cargo-test.html): shared cache and a separate core check.
- [Vite glob import](https://vite.dev/guide/features.html#glob-import): splitting into modules loaded on demand.
- [Git worktree](https://git-scm.com/docs/git-worktree): separate working directories, index and artifacts for agents.
- [The affected principle](https://nx.dev/docs/features/ci-features/affected) without an orchestrator: `check changed` picks changed slices by Git paths. It does not pick consumers of their public entries and operations; the full check on GitHub (a `check/**` branch) checks them. Shared changes need the full check.
