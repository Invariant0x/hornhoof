#!/usr/bin/env bash
# Public logs (#84): no machine names, addresses, keys or company data in the evidence. Fails when it finds any.
set -euo pipefail
dir=${1:?evidence folder}
bad=0
host=$(hostname)
if grep -rIn --fixed-strings -e "$host" "$dir" >/dev/null 2>&1; then echo "SCRUB: the host name is in the evidence" >&2; bad=1; fi
if grep -rInE '\b([0-9]{1,3}\.){3}[0-9]{1,3}\b' "$dir" | grep -vE '127\.0\.0\.1|0\.0\.0\.0' >/dev/null 2>&1; then echo "SCRUB: an IPv4 address is in the evidence" >&2; bad=1; fi
if grep -rInE 'ghp_[A-Za-z0-9]{20,}|github_pat_|-----BEGIN [A-Z ]*PRIVATE|AKIA[0-9A-Z]{16}|xox[baprs]-|[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[a-z]{2,}' "$dir" >/dev/null 2>&1; then echo "SCRUB: a key, token or e-mail address is in the evidence" >&2; bad=1; fi
[[ $bad -eq 0 ]] && echo "SCRUB: clean (host name, IPv4, key patterns, e-mail addresses)"
exit $bad
