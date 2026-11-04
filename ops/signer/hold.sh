#!/usr/bin/env bash
# The signer's hold tool: `hold.sh <inputs> <out>` puts a client's build in the mirror for the contract it speaks, with the record a roll onto that contract waits on (r2.sh): every file under inputs/build/held/, for the client env CLIENT names and the contract inputs/build/contract.txt names.
# It serves the clients nothing offers by itself (web, which a deploy takes from its record, and harness-extension-local, which takes it from its record on a newer node), and reads the R2 credentials from the keychain (ops/signer/README.md).
set -euo pipefail
inputs=${1:?the inputs folder the signer hands over}
out=${2:?the folder the signer keeps}
client=${SIGNER_ENV_CLIENT:?the job names its client in env CLIENT}
source "$(dirname "$0")/r2.sh"
read -r contract _ < "$inputs/build/contract.txt"
if ! [[ "$contract" =~ ^[0-9]+$ ]]; then
  echo "hold: the build's contract is $contract, not a whole number: nothing held" >&2
  exit 1
fi
held=()
for file in "$inputs"/build/held/*; do
  if [[ -f "$file" ]]; then held+=("$file"); fi
done
if [[ ${#held[@]} -eq 0 ]]; then
  echo "hold: the build kept nothing under held/: nothing held" >&2
  exit 1
fi
r2_open
hold "$client" "$contract" '{}' "${held[@]}"
mkdir -p "$out"
echo "hold: $publisher/contract/$contract/$client.json names ${#held[@]} file(s) of $SIGNER_COMMIT"
