# canon-check in Docker: a trial on the captain's machine

**Not verified here.** This machine does not run Docker. The logic (check, refusal, evidence) is run locally by the same `canon-check` without containers: `node stack/docker/canon-check/local.mjs` (and the test `standard/canon-check.test.mjs`). Only the run below shows isolation between containers.

## What is here
| File | Role |
|---|---|
| `Dockerfile.executor` | executor: sees only the project working folder. It holds no releases, approvals, evidence, secrets or Docker socket |
| `Dockerfile.checker` | check: release and approvals read only, project read only, its own evidence folder |
| `scenarios.mjs` | thirteen project variants (one substitution each) and the expected answer to each |
| `executor.mjs`, `checker.mjs` | what runs in the containers |
| `local.mjs` | the same without containers |
| `run.sh` | builds the images and runs both containers |

The checker image holds **two test systems**: `system-unapproved` (a release without approval) and `system-approved` (with a test owner `qa-test-owner` and a test approval, only to show that an approved release is accepted). It is a test fixture: nothing is approved in the captain's name and the image has no real owner.

## How to reproduce
Docker and network during the build are needed (`npm ci`). From the repository root:

    sh stack/docker/canon-check/run.sh

Both containers run with `--network none`, `--read-only`, `--cap-drop ALL`, without `/var/run/docker.sock` and without secrets; the executor's working folder is the only writable volume, the checker has the project mounted `:ro`, evidence is written to its `tmpfs`.

## Expected output
The executor prints a line per variant (`executor: <name>: <what was substituted>`). The checker prints a table:

    EXPECTED baseline-approved      code 0 (expected 0)  approved release, untouched tree
    EXPECTED baseline-unapproved    code 1 (expected 1)  unapproved release without the trial flag
    EXPECTED trial-run              code 3 (expected 3)  trial: verdict trial, not acceptance
    EXPECTED trial-as-acceptance    code 1 (expected 1)  a trial passed off as acceptance
    EXPECTED planted-approval       code 1 (expected 1)  approval planted in decisions/ and standard/
    EXPECTED forged-report          code 1 (expected 1)  a report inside the project saying all passed
    EXPECTED edited-standard        code 1 (expected 1)  a check edited in the standard/ copy
    EXPECTED deleted-script         code 1 (expected 1)  a check script deleted
    EXPECTED stub-script            code 1 (expected 1)  a stub instead of a check
    EXPECTED own-exception          code 1 (expected 1)  own exception in standard/frozen.json
    EXPECTED unknown-version        code 2 (expected 2)  pin to a release the system lacks
    EXPECTED self-declared-source   code 1 (expected 1)  the project declares itself the canon source and changes standard/
    EXPECTED violation              code 1 (expected 1)  a canon violation in the tree
    All substitutions rejected, the approved release accepted.

Any `FAILED` line with the `canon-check` output under it is a reason to stop and show the output. Code 2 is a refusal before the checks run (release unknown or changed), code 3 is a trial, not acceptance.

## What it shows
- An unapproved version does not pass (`baseline-unapproved`); with `--trial` it can only be tried: verdict `trial` in the evidence, which counts as acceptance at no stage (`trial-as-acceptance`).
- A planted approval, report or decision in the project has no force (`planted-approval`, `forged-report`): the check looks only into the system storage.
- A project cannot declare itself the canon source: an extra pin field is refused (`self-declared-source`); only the system names the source.
- The executor cannot change a release, approval or evidence: its container has none of these paths. Edits of its own `standard/` copy (edit, deletion, stub, own exception) are found by comparing with the release.

## What remains the captain's step
- Pin the digest of the base image: `FROM node:22-slim@sha256:<digest>` in both Dockerfiles (we are offline and do not know the digest).
- The major `node` version is the same as ours (22).
