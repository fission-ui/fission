#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

branch="$(git config --file .gitmodules --get submodule.third_party/vello.branch)"
if [[ "$branch" != fission-integration-0.5 ]]; then
  echo >&2 "error: third_party/vello must track the fork's fission-integration-0.5 branch"
  exit 1
fi
remote_ref="refs/remotes/origin/$branch"
snapshot="$(git rev-parse HEAD:third_party/vello)"
checkout="$(git -C third_party/vello rev-parse HEAD)"
if [[ "$checkout" != "$snapshot" ]]; then
  echo >&2 "error: the Vello checkout differs from the committed gitlink; run git submodule update"
  exit 1
fi

# These are the same sources under two distribution paths: Cargo's Git
# source is used by this workspace, and the submodule is used for publishing
# the fork crates. Do not qualify one set of sources and publish another.
python3 - "$snapshot" "$branch" <<'PY'
import sys
import tomllib

snapshot, branch = sys.argv[1:]
expected = f"git+https://github.com/fission-ui/vello.git?branch={branch}#{snapshot}"
with open("Cargo.lock", "rb") as source:
    packages = tomllib.load(source)["package"]
for name in (
    "fission-vello-common", "fission-glifo", "fission-vello-gpu-shaders",
    "fission-vello-cpu", "fission-vello-gpu",
):
    entries = [p for p in packages if p["name"] == name]
    if len(entries) != 1 or entries[0].get("source") != expected:
        sys.exit(f"error: {name} must resolve to the Vello release snapshot {snapshot} on {branch}")
PY

refspec="refs/heads/$branch:$remote_ref"
git -C third_party/vello fetch --no-tags origin "$refspec"
if [[ "$(git -C third_party/vello rev-parse --is-shallow-repository)" == true ]] &&
   ! git -C third_party/vello merge-base --is-ancestor "$snapshot" "$remote_ref"; then
  git -C third_party/vello fetch --no-tags --unshallow origin "$refspec"
fi
if ! git -C third_party/vello merge-base --is-ancestor "$snapshot" "$remote_ref"; then
  echo >&2 "error: the recorded Vello checkout is not integrated into origin/$branch"
  exit 1
fi

echo "Vello tracks $branch at tested snapshot $snapshot"
