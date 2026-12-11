#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"

manifest_paths=(Cargo.toml)
while IFS= read -r manifest; do
  # Standalone regression fixtures may deliberately link two source revisions.
  # They are not publishable crates; verify that explicitly before excluding them.
  if [[ "$manifest" == */tests/fixtures/*/Cargo.toml ]] &&
     python3 - "$manifest" <<'PY'
import sys
import tomllib
with open(sys.argv[1], "rb") as source:
    manifest = tomllib.load(source)
sys.exit(0 if manifest.get("package", {}).get("publish") is False else 1)
PY
  then
    continue
  fi
  manifest_paths+=("$manifest")
done < <(find crates -name Cargo.toml -type f | sort)

if rg -n '^\s*\[(patch|replace)(\.|\])' "${manifest_paths[@]}"; then
  echo >&2 "error: publishable Fission manifests must not override registry dependencies with [patch] or [replace]"
  exit 1
fi

# Cargo uses the Git source for workspace builds and the named registry
# version for published packages. Permit only the two renderer dependencies
# that need this to be discoverable from an external Fission Git checkout.
python3 - "${manifest_paths[@]}" <<'PY'
import sys
import tomllib
from pathlib import Path

renderer = Path("crates/rendering/fission-render-vello/Cargo.toml")
approved = {
    ("dependencies", "vello_cpu"): ("fission-vello-cpu", "vello_cpu"),
    ("dependencies", "vello_gpu"): ("fission-vello-gpu", "vello_gpu"),
}
fork_url = "https://github.com/fission-ui/vello.git"
fork_branch = "fission-integration"
failed = False


def git_entries(value, keys=()):
    if not isinstance(value, dict):
        return
    if "git" in value:
        yield keys, value
    for key, child in value.items():
        yield from git_entries(child, (*keys, key))


for manifest in map(Path, sys.argv[1:]):
    with manifest.open("rb") as source:
        for keys, entry in git_entries(tomllib.load(source)):
            fork = approved.get(keys) if manifest == renderer else None
            if fork is not None:
                package, directory = fork
                with (Path("third_party/vello") / directory / "Cargo.toml").open("rb") as spec:
                    fork_package = tomllib.load(spec)["package"]
                if (
                    entry.get("package") == fork_package["name"] == package
                    and entry.get("version") == fork_package["version"]
                    and entry.get("git") == fork_url
                    and entry.get("branch") == fork_branch
                    and not entry.keys() & {"rev", "tag", "path", "registry", "registry-index"}
                ):
                    continue
            print(
                f"error: {manifest}: {'.'.join(keys)} must use the registry or an approved "
                "versioned Fission renderer fork dependency",
                file=sys.stderr,
            )
            failed = True
sys.exit(failed)
PY

# Fission owns and publishes these forks under `fission-*` names. A dependency
# on one may use its local path for repository builds but must name the
# published version for crates.io. The forks are published first, in this order:
# fission-vello-common, fission-vello-gpu-shaders, fission-glifo,
# fission-vello-cpu, fission-vello-gpu, then fission-render-vello and the
# crates that depend on it.
approved_forks=(
  "fission-vello-common:third_party/vello/vello_common"
  "fission-vello-gpu-shaders:third_party/vello/vello_gpu_shaders"
  "fission-glifo:third_party/vello/glifo"
  "fission-vello-cpu:third_party/vello/vello_cpu"
  "fission-vello-gpu:third_party/vello/vello_gpu"
)

status=0
while IFS= read -r hit; do
  manifest="${hit%%:*}"
  rest="${hit#*:}"
  line_number="${rest%%:*}"
  line="${rest#*:}"
  path="$(sed -n 's/.*path *= *"\([^"]*\)".*/\1/p' <<<"$line")"
  package="$(sed -n 's/.*package *= *"\([^"]*\)".*/\1/p' <<<"$line")"
  version="$(sed -n 's/.*version *= *"\([^"]*\)".*/\1/p' <<<"$line")"
  resolved="$(cd "$(dirname "$manifest")" 2>/dev/null && cd "$path" 2>/dev/null && pwd || true)"
  fork_dir=""
  for fork in "${approved_forks[@]}"; do
    if [[ "$package" == "${fork%%:*}" && "$resolved" == "$repo_root/${fork#*:}" ]]; then
      fork_dir="${fork#*:}"
    fi
  done
  if [[ -z "$fork_dir" ]]; then
    echo >&2 "error: $manifest:$line_number depends on a third_party path that is not an approved Fission fork package"
    status=1
    continue
  fi
  if [[ -z "$version" ]]; then
    echo >&2 "error: $manifest:$line_number must name the published version of $package"
    status=1
    continue
  fi
  fork_version="$(sed -n 's/^version *= *"\([^"]*\)".*/\1/p' "$fork_dir/Cargo.toml" | head -n 1)"
  if [[ "$version" != "$fork_version" ]]; then
    echo >&2 "error: $manifest:$line_number requires $package $version, but $fork_dir/Cargo.toml is $fork_version"
    status=1
  fi
done < <(rg -n --no-heading --with-filename 'path\s*=\s*"[^"]*third_party/' "${manifest_paths[@]}" || true)

if [[ $status -ne 0 ]]; then
  exit 1
fi

echo "published dependency boundaries are registry-resolvable"
