# Working on project "{{title}}"

Write to the user in Russian unless they chose another language. Before creating a file, find its place in the table below. Do not introduce your own tree variants: only the system owner changes the canon.

<!-- canon:begin -->
<!-- canon:end -->

The project is checked outside this folder: `canon-check <project root> --stage feature`. A result inside the project gives no trust.

Project decisions are `decisions/<id>.md`, runs `runs/<id>/README.md`; these folders appear with the first record. `access.json` limits what the tool hands out; real separation is a separate root with separate permissions.

## Finite iterations (P4)

- One iteration is one confirmed problem with a recorded goal, base, measurement/defect, area (`scope`), budget and stop condition (`node standard/iterations.mjs start --spec <file>`). State is kept in `.history/iterations.json` and survives a restart.
- For one root cause `(cause, context)`: 1st case, reproduce and check; 2nd, analyse with the previous decision; 3rd, a local patch is forbidden until an independent review of the block. A stop on budget or lack of progress does not block independent tasks (`node standard/iterations.mjs queue`).
- Allowed outcomes: `delivered`, `deleted` (removing the superfluous while keeping guarantees) and `no-changes-needed` (no open defect). The executor hands in only as `ready-for-review` and does not weaken checks.
