# Working with tasks

Write to the person in their language: Russian unless they chose another. First read ARCHITECTURE.md and see the current set with `npm run feature -- list`.

**New project.** Every project the system creates follows one canon: [decisions/canon-for-projects.md](decisions/canon-for-projects.md). It says where each file goes (any language, a screen only where people need one; projects without code keep `decisions/` and `runs/`), what is checked and by whom. Only the owner may deviate from the canon or change it.

## Main rule: as simple as possible

The owner's rule, for every performer and reviewer.

- Build the basic function by the shortest path that works; extend when it proves not enough.
- No states, modes, settings, buttons, warnings or protection "just in case". If the task is solved without it, it must not exist.
- Before adding, see what can be removed. One action, one mechanism.
- Tempted to do more than asked: write no code, ask whoever gave the task in one sentence.
- Simplicity does not cancel the essentials: no data loss, no leaked keys or passwords, no external action repeating by itself without a check, checks pass.
- A reviewer returns excess like an error, naming what to remove.
- Simplify what is already too complex: in your slice propose removals along with the current task, report others'. A disputed change to what a person sees goes to the owner as a short question with a recommendation.

## The model thinks, the prompt does not

The owner's rule, binding for every performer and reviewer. Only the owner changes it.

- A text for a model says who it is, what is there, which commands it has and what each one does. Nothing else.
- No conditions, neither in the text nor in the code around it: no "if they say this, answer that", no sample words of a person, no order of steps, no limits on how to think or speak.
- A prompt never stands in for a function. What must hold whatever the model says is held by code: who may do it, no work lost, nothing paid twice, no key shown. Everything else the model decides, and the server does not refuse it for its order or its wording.
- A model acted wrongly in a trial: look for what to take away. A phrase or a branch added for that case is a patch, and the reviewer returns it.
- Texts for models only get shorter. One that has to grow goes to the owner first, with the reason.

## From request to slices

1. For each result write who does what and how success or error is seen. One finished scenario with UI, API, rules and tests is one slice. If the scenario exists, extend it; no empty double.
2. A slice lies in `src/slices/<id>`. A shared application scenario has id `shared/<name>`, a direction's scenario `directions/<direction>/<name>`; ids use lowercase English letters, digits and hyphens. Domain rules start inside the slice. A change of shared contracts is its own step before dependent tasks start.
3. For several new slices write a JSON array per README, with `after` only for real dependencies within the batch. Run `npm run feature -- plan -` with the JSON on stdin. Show the order, the owner of each directory, acceptance criteria and risks. If the user asked only for a plan, stop here.
4. To implement, apply the same plan with `npm run feature -- apply -` or create one slice with `add`. The generator makes a skeleton: implement the behaviour and replace stub tests with tests of the acceptance criteria.

<!-- canon:begin -->
This section is generated from `standard/canon/rules.json`. After changing the rules run `node standard/memo.mjs --write`.

### Slice address and dependencies

The public ID repeats the path inside `src/slices/`. A shared scenario lives in `src/slices/shared/<name>`, a direction scenario in `src/slices/directions/<direction>/<name>`. The `id` field comes first in `feature.json`.

A direction holds any number of independent slices. A name may repeat in another direction. No nested slices, no empty directions. Keep another look of the same screen in `ui/web/looks/<look>`, make other behaviour its own slice.
Shared scenarios do not reach into directions. One direction does not depend on another. Within your own area, and from a direction into the shared part, only the public entry, contracts and the owner's declared operations are allowed.

For a slice with a screen set `"screen": true` and implement `ui/web/view.tsx`. A server scenario needs only a passport, an API and tests. Create it with `npm run feature -- add shared/report --no-screen` or with `"screen": false` in the plan.

### Working through Git

1. No work starts or counts as done without a repository. As the first step the project lead (first officer) offers to create one or name an existing one. While there is no remote repository, work goes into local Git and the lead insists on a remote: a local one is lost with the computer.
2. Each executor has its own branch. The project lead decides how to split branches.
3. A task is finished when its result is pushed to the repository: code, texts, tables, decisions. What is in the branch is what gets accepted. Keys and other people's personal data do not go there; large materials are given as a link.
4. While working, check only your own slice: the full build and all tests run on GitHub once the branch is pushed, and it is merged after they are green (no checks there yet: write them; a project not on GitHub: run the full check once before merging).
5. Branches do not pile up: the duty agent merges the accepted ones, deletes the merged and builds versions from the result. Unaccepted and unfinished work is not deleted.
6. The project team decides in what order and how to merge.

### Before handing in

Check links to materials in a clean copy. The approved release is compared by the system outside the project being edited. Changing the standard's version or files without an accepted release blocks handing in.
Consult ARCHITECTURE.md first. A technical mechanism for several slices belongs to the platform. Ask the host for access to the slice's data. For every restriction, check refusal on a violating example and success on a correct one.

### Where to put a file

| Purpose | The only address |
| --- | --- |
| Decisions, approved sketches, plan and change history | decisions/ |
| Canon version, templates, checks and their tests | standard/ |
| Build settings of a target, packaging, tools | stack/<target>/ or the place the stack itself prescribes |
| Startup, routing and dependency wiring | src/app/<target>/ |
| Reusable technical mechanisms | src/platform/ |
| Imported external contract, read only | src/external/<slice>/ |
| Feature and local criteria | src/slices/<id>/feature.json |
| Public commands, events, formats | src/slices/<id>/contract/ |
| Rules, permission checks and changes to own data | src/slices/<id>/logic/ |
| Screens and client resources | src/slices/<id>/ui/<target>/ |
| Tests of behaviour, refusals and contracts | src/slices/<id>/tests/ |

The root allows only `project.json`, `access.json`, `Cargo.toml`, `Cargo.lock`, `package.json`, `package-lock.json`, `tsconfig.json`, `.gitignore`, `.dockerignore`, `AGENTS.md`, `ARCHITECTURE.md`, `README.md` and the folders `standard`, `decisions`, `runs`, `stack`, `src`. Nothing unused: no empty folders, no empty files.

History access: `access.json` limits what the tool hands out; real separation is a separate root with separate permissions; `*` in readers means any principal, not only project members; large materials live outside the repository (ref like store:<path>, version, sha256), check with node standard/history.mjs check <root> --store <folder>.
<!-- canon:end -->

## Parallel work

- One performer owns one slice directory. For simultaneous work use separate branches and worktrees from a common base: create all skeletons in the base first, or each skeleton only in its branch.
- A performer's task names ID, path, acceptance criteria, contract, predecessors and check command. A local task does not change neighbouring slices, the shared shell, dependencies or lock files; a needed shared change is a separate task.
- Use declared contracts and public entries in the allowed direction, never a neighbour's internal modules or data. Get rights in the platform for files and settings. Slice styles are CSS Modules. No shared registry, export index or cross-cutting test file.
- After a local edit run `npm run check -- <id>` (core: `npm run check -- core`; a branch: `npm run check -- changed main`). No watch, whole test suite or undiagnosed retries at each step.
- Here GitHub checks only `check/**` branches: push the commit to `check/<name>`, and merge after it is green. The report lists checked scenarios, actual commands and remaining limits.

## Definition of Done

For every planned function and every fix changing its behaviour. The owner of the work checks **their slice and integration points before hand-in**; the integrator repeats on the merged version **before marking ROADMAP.md**. Done refers to a particular version: later changes need the affected path rechecked. For small changes say why an item does not apply.

- [ ] **Result.** ID, base and final commits, owner, changed directories, how to reproduce each criterion of FEATURES.md. Check the path from input to visible result and the refusal path. No test data in place of a real service.
- [ ] **Boundaries.** Diff against base; entries through UI, routes, storage, background tasks, events and all consumers of a changed contract. Domain rules stay in their slice; host only assembles and passes dependencies. No internal files, CSS or storage of a neighbour. Shared contracts agreed before dependent changes.
- [ ] **Reuse.** Look for similar implementations in the worktree and neighbouring changes. One operation, one owner and one execution path from all screens; shared components and tokens. Remove duplicates, dead branches, extra packages and links, stubs, debug buttons and hidden old APIs. Do not move domain rules into shared utilities for a few matching lines.
- [ ] **Size and readability.** In changed and new functions weigh length, branching, nesting and number of duties; review the most grown functions and files by place. Separate parsing, decision and effects where they are hard to check independently. Give the reason for remaining complex places. No mechanical splitting; no hidden warning without analysis.
- [ ] **Failures and data.** Server-side authorisation, project and profile boundaries, revoked rights, cancel, timeout, repeated command, concurrent changes, lost connection, pause and recovery. Stored data needs a new and an upgraded project. No secrets in responses, logs, test artifacts or snapshots. A repeated entry does not repeat an external action.
- [ ] **Checks.** `git diff --check`, `npm run lint`, `npm run check -- <id>` for each changed slice; a branch: `npm run check -- changed <base>`; core: `npm run check -- core`; infrastructure: the affected tool's tests. The full build, all tests and the Rust checks (fmt, clippy) run on GitHub for a commit pushed to a `check/<name>` branch. Compare remarks with the base. Do not call a failed check successful or turn rules off to pass.
- [ ] **Scenarios and interface.** For a fix reproduce the defect and check the fixed path. A rule's check catches a violating example and passes a correct one. After UI changes look yourself at the affected states on computer and phone: localisation, window size, keyboard, scroll, back and re-entry. Do not pin unapproved layout with many snapshot tests.
- [ ] **Integration.** A branch is merged after its GitHub checks are green. The integrator reviews the final diff, compatibility with parallel changes, neighbouring scenarios and code quality at the joints; platform changes add the affected isolated configurations. No whole-project checks after every intermediate fix.
- [ ] **Architecture review.** Before acceptance an independent reviewer, not the author, checks against ARCHITECTURE.md, this file and decisions/: the rule is in its layer and slice, written once, no patch instead of a solution. Texts for models and the code around them keep the rule "The model thinks, the prompt does not". Remarks give file, line and smallest right fix, apart what to fix before release and what can wait. The verdict is part of acceptance; no remarks is written so.
- [ ] **Report and decision.** Command results with separate counts of passed, failed and skipped tests, screens checked, limits of real access. Per remark: file, cause, fix, proof. With an open criterion, new error, broken boundary or unchecked essential path return to the owner. Mark apart "ready for check", "accepted in the common build" and "installed". Only confirmed work counts. The map is updated at each acceptance.

## Finite iterations and continuous improvement (P4)

Contract: [decisions/p4-finite-iterations.md](decisions/p4-finite-iterations.md).

- **Before starting:** one iteration solves one confirmed problem; fix goal, base, measurement or reproducible defect, expected result, risk, `scope`, budget and stop condition (`npm run check -- iteration start --spec <file>`). Questions about rights, data or behaviour go to the owner before any code edit (`requiresOwnerDecision: true`).
- **Run and stop:** with `HORNHOOF_ITERATION=<id>` (or `--iteration <id>`) `npm run check` and `npm run feature` count attempts in `.history/iterations.json` (survives restarts, counts a repeated command once) and stop the task on spent budget, no progress or leaving `scope`, without blocking independent tasks (`npm run check -- iteration queue`).
- **Third repeat rule:** for one root cause `(cause, context)` the 1st case needs reproduction and result check, the 2nd analysis linking the previous decision (`--prior-decision`), the 3rd forbids a new local patch (`escalated-review`) until another performer reviews the block (`iteration review --reviewer <other>`).
- **Minimal outcome and acceptance:** `delivered`, `deleted` (removing code/tests/dependencies with guarantees kept) and `no-changes-needed` (audit without an open defect) are equal. The performer moves a task only to `ready-for-review` (`iteration finish` + `iteration gate`); weakening checks or accepting your own edits of `standard/` is forbidden.

## Captain's priority

The next task is set by the owner's latest decision; release order may change. Add new ideas under stable IDs. At each completed stage update ROADMAP.md, FEATURES.md and related criteria. Strike through only the checked part. Say how to open the result and separate the available version from sketches. If a personal sign-in to a service is needed, mark the limit of the check.
