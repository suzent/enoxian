#!/usr/bin/env bash
# The Android app's tests, with a real desktop for the app to join.
#
# They run on this computer, on Robolectric, with the app's own core built for
# it. Set ENOXIAN_TEST_SHOTS to a folder to keep pictures of the screens.
#
# Usage: ./scripts/test-android.sh
set -euo pipefail
cd "$(dirname "$0")/.."

ENOX="${ENOX:-$PWD/target/debug/enox}"
T=$(mktemp -d)
PORT="${PORT:-36581}"
SERVER_PORT="${SERVER_PORT:-36582}"
export ENOXIAN_HOME="$T/desktop" ENOXIAN_API="http://127.0.0.1:$PORT"
PIDS=()
cleanup() {
    for pid in "${PIDS[@]}"; do kill "$pid" 2>/dev/null || true; done
    rm -rf "$T"
}
trap cleanup EXIT
wait_for() {
    local desc="$1"; shift
    for _ in $(seq 40); do
        if "$@" > /dev/null 2>&1; then return; fi
        sleep 1
    done
    echo "$desc" >&2
    tail -n 20 "$T/daemon.log" >&2
    exit 1
}
api() { curl -sf -H "Authorization: Bearer $(cat "$ENOXIAN_HOME/api.token")" "$ENOXIAN_API$1"; }

if [[ "$ENOX" == "$PWD/target/debug/enox" ]]; then cargo build --bins -q; fi
ENOXIAN_HOME="$T/server" "$ENOX" bootstrap serve --port "$SERVER_PORT" > "$T/server.log" 2>&1 &
PIDS+=($!)
"$ENOX" daemon run --port "$PORT" > "$T/daemon.log" 2>&1 &
PIDS+=($!)
wait_for "the daemon never became reachable" api /circles
"$ENOX" init --name desktop --dir "$T/ws" > /dev/null
CIRCLE=$(api /circles | grep -oE '[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}' | head -1)
has_addr() { api "/circles/$CIRCLE/api/status" | grep -q quic-v1/p2p; }
wait_for "the daemon reported no address" has_addr
"$ENOX" --circle "$CIRCLE" say "hello from the desktop" > /dev/null
ENOXIAN_TEST_INVITE=$("$ENOX" invite "$CIRCLE" --rendezvous "127.0.0.1:$SERVER_PORT" 2>&1 \
    | grep -oE 'enoxian://[^ ]+' | head -1)
export ENOXIAN_TEST_INVITE

(cd mobile/android && env -u ENOXIAN_HOME ./gradlew :app:testDebugUnitTest "$@")

api "/circles/$CIRCLE/api/chat" | grep -qF "hello from Android" \
    || { echo "the desktop never heard the app" >&2; exit 1; }
echo "The desktop heard the app."
