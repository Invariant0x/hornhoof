# Working on project "{{title}}"

Write to the user in Russian unless they chose another language. Before creating a file, find its place in the table below. Do not introduce your own tree variants: only the system owner changes the canon.

Any language and technology: choose what fits; a screen only where people need one. A project without code has no `src/`.

<!-- canon:begin -->
<!-- canon:end -->

The project is checked outside this folder: `canon-check <project root> --stage feature`. A result inside the project gives no trust.

The folders appear with the first file: a project has no empty folders.

- A decision is a file `decisions/<id>.md`: what was decided, why, what the options were, who approved, what replaced it. The identifier is lowercase Latin letters, digits and hyphen.
- A run is a file `runs/<id>/README.md`: goal, executor, decisions and skills used, inputs, method, evidence, outcome and what next. Run files go into the subfolders `inputs/`, `drafts/`, `approved/`, `results/`; their state (draft, approved, rejected, replaced) is in `runs/<id>/artifacts.json`: `{"artifacts": [...]}`.
- The `.history/` index is rebuilt from these files and is not part of the repository: `node standard/history.mjs index . --write`. Checking records: `node standard/history.mjs check .`.
- `access.json` limits what the tool hands out; real separation is a separate root with separate permissions.

## Finite iterations (P4)

- One iteration is one confirmed problem with a recorded goal, base, measurement/defect, area (`scope`), budget and stop condition (`node standard/iterations.mjs start --spec <file>`). State is kept in `.history/iterations.json` and survives a restart.
- For one root cause `(cause, context)`: 1st case, reproduce and check; 2nd, analyse with the previous decision; 3rd, a local patch is forbidden until an independent review of the block. A stop on budget or lack of progress does not block independent tasks (`node standard/iterations.mjs queue`).
- Allowed outcomes: `delivered`, `deleted` (removing the superfluous while keeping guarantees) and `no-changes-needed` (no open defect). The executor hands in only as `ready-for-review` and does not weaken checks.
