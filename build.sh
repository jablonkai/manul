#!/usr/bin/env bash
# Assembles the distributable manul.sh from the src/ modules. Run it after
# editing anything under src/; CI fails if the committed manul.sh is stale.
# Modules are concatenated in filename order (the NN- prefix), each stripped
# of its own shebang, with a blank line between them.
set -eu

cd "$(dirname "$0")"

modules=(src/[0-9][0-9]-*.sh)

{
  cat <<'HEADER'
#!/usr/bin/env bash
# manul — updates all dev tooling on this machine and keeps agent skills in
# sync, globally and per project. Each step is visually separated; failures in
# one step do not abort the rest. Run `manul --help` for options.
#
# GENERATED FILE — assembled from src/*.sh by ./build.sh. Do not edit this
# file directly; edit the module in src/ and rerun ./build.sh.
HEADER
  for f in "${modules[@]}"; do
    printf '\n'
    tail -n +2 "$f"   # drop the per-module shebang
  done
} > manul.sh.tmp

# Never replace a working manul.sh with one that does not parse — on the
# modern interpreter and on /bin/bash (the bash 3.2 gate, when present).
bash -n manul.sh.tmp
[[ -x /bin/bash ]] && /bin/bash -n manul.sh.tmp

mv manul.sh.tmp manul.sh
chmod +x manul.sh
echo "built: manul.sh ($(wc -l < manul.sh | tr -d ' ') lines from ${#modules[@]} modules)"
