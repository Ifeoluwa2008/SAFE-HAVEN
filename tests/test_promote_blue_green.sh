#!/usr/bin/env bash
set -euo pipefail

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
temp_dir=$(mktemp -d)
trap 'rm -rf "$temp_dir"' EXIT

cat >"$temp_dir/kubectl" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >>"$KUBECTL_LOG"
if [[ "$*" == *"get virtualservice safe-haven"* ]]; then
    printf '%s\n' "${ACTIVE_SLOT:-blue}"
fi
MOCK
chmod +x "$temp_dir/kubectl"

export KUBECTL_LOG="$temp_dir/kubectl.log"
export PATH="$temp_dir:$PATH"

bash "$repo_root/scripts/promote_blue_green.sh" green \
    ghcr.io/example/safe-haven-backend:0123456789abcdef

grep -q 'set image deployment/safe-haven-green safe-haven=ghcr.io/example/safe-haven-backend:0123456789abcdef' "$KUBECTL_LOG"
grep -q 'scale deployment/safe-haven-green --replicas=2' "$KUBECTL_LOG"
grep -q 'rollout status deployment/safe-haven-green --timeout=5m' "$KUBECTL_LOG"
grep -q '"subset":"green"' "$KUBECTL_LOG"

: >"$KUBECTL_LOG"
if ACTIVE_SLOT=blue bash "$repo_root/scripts/promote_blue_green.sh" blue \
    ghcr.io/example/safe-haven-backend:0123456789abcdef; then
    echo "Expected promotion of the active slot to be rejected." >&2
    exit 1
fi
if grep -q 'set image' "$KUBECTL_LOG"; then
    echo "The active slot must not be modified." >&2
    exit 1
fi

echo "Blue/green promotion checks passed."
