# Working on project "{{title}}"

Write to the user in Russian unless they chose another language. The project has no code: no `src/` and no `stack/`.

<!-- canon:begin -->
<!-- canon:end -->

The folders `decisions/` and `runs/` appear with the first record: a project has no empty folders.

- A decision is a file `decisions/<id>.md`: what was decided, why, what the options were, who approved, what replaced it. The identifier is lowercase Latin letters, digits and hyphen.
- A run is a file `runs/<id>/README.md`: goal, executor, decisions and skills used, inputs, method, evidence, outcome and what next. Run files go into the subfolders `inputs/`, `drafts/`, `approved/`, `results/`; these also appear with the first file.
- The state of run files (draft, approved, rejected, replaced) is in `runs/<id>/artifacts.json`: `{"artifacts": [...]}`.
- The `.history/` index is rebuilt from these files and is not part of the repository: `node standard/history.mjs index . --write`. Checking records: `node standard/history.mjs check .`.
- Reuse goes by identifier and history, respecting access.
- Access is `access.json` in the project root: `access.json` limits what the tool hands out; real separation is a separate root with separate permissions.
- Finite iterations (P4): every task records goal, base, result criterion, budget and stop condition; on the 3rd repeat of one root cause `(cause, context)` an independent review is required instead of a local edit; removing superfluous material and the outcome "no changes needed" without an open defect are allowed; state is kept in `.history/iterations.json` (`node standard/iterations.mjs status`).
