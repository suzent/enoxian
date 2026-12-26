#!/usr/bin/env bash
# A client that keeps no files (`enoxian-core`'s `chat_client` example, which
# stands in for the phone apps) talking to a real daemon.
#
# Verifies: it joins with an ordinary invite, messages go both ways
# and tasks reach it, a file edited meanwhile never does, and it catches up
# after being away.
#
# Usage: ./scripts/test-chat-only.sh
# Set ENOX to an older `enox` to check the client against a peer that does not
# know about clients without files.
set -euo pipefail

ENOX="${ENOX:-./target/debug/enox}"
CLIENT="${CLIENT:-./target/debug/examples/chat_client}"
T=$(mktemp -d)
D1="$T/d1/.enoxian"
D2="$T/d2/.enoxian"
PORT="${PORT:-36551}"
DAEMON=""
PHONE=""

ok()      { echo "  ✓ $*"; }
section() { echo; echo "── $* ──"; }
fail() {
    echo "  ✗ $*"
    echo; echo "── daemon log (tail) ──"; tail -n 15 "$T/daemon.log" 2>/dev/null || true
    echo; echo "── client output (tail) ──"; tail -n 15 "$T/client.log" 2>/dev/null || true
    exit 1
}
trap 'fail "failed at line $LINENO"' ERR
cleanup() {
    [[ -n "$PHONE" ]] && kill "$PHONE" 2>/dev/null || true
    [[ -n "$DAEMON" ]] && kill "$DAEMON" 2>/dev/null || true
    # The daemon saves before it exits; removing its files meanwhile fails.
    wait 2>/dev/null || true
    rm -rf "$T"
}
trap cleanup EXIT

wait_for() {
    local desc="$1" timeout="$2"; shift 2
    local waited=0
    until "$@" 2>/dev/null; do
        sleep 1
        waited=$((waited + 1))
        (( waited < timeout )) || fail "$desc (timed out after ${timeout}s)"
    done
}
enox1() { ENOXIAN_HOME="$D1" ENOXIAN_API="http://127.0.0.1:$PORT" "$ENOX" "$@"; }
api() {
    curl -sf --retry 5 --retry-delay 1 -H "Authorization: Bearer $(cat "$D1/api.token")" \
        "http://127.0.0.1:$PORT$1"
}
said() { grep -qF "$1" "$T/client.log"; }
daemon_heard() { api "/circles/$CIRCLE_ID/api/chat" | grep -qF "$1"; }
start_client() {
    : > "$T/client.log"
    ENOXIAN_HOME="$D2" ENOXIAN_DEVICE_LABEL=phone "$CLIENT" "$CIRCLE_ID" \
        < "$T/say" > "$T/client.log" 2>&1 &
    PHONE=$!
    exec 3> "$T/say"
}

section "Build"
if [[ "$ENOX" == ./target/debug/enox ]]; then cargo build --bins -q; fi
cargo build -q -p enoxian-core --example chat_client
ok "built"

section "Start a daemon with a circle"
mkdir -p "$D1" "$D2" "$T/ws1"
ENOXIAN_DEVICE_LABEL=desktop ENOXIAN_HOME="$D1" \
    "$ENOX" daemon run --port $PORT > "$T/daemon.log" 2>&1 &
DAEMON=$!
up() { [[ -f "$D1/api.token" ]] && api /circles > /dev/null; }
wait_for "daemon never became reachable" 40 up
INVITE=$(enox1 init --name chatonly --dir "$T/ws1" 2>&1 | grep -oE 'enoxian://[^ ]+' | head -1)
CIRCLE_ID=$(api /circles | grep -oE '[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}' | head -1)
[[ -n "$INVITE" && -n "$CIRCLE_ID" ]] || fail "no invite or circle"
has_addr() { api "/circles/$CIRCLE_ID/api/status" | grep -q quic-v1/p2p; }
wait_for "daemon reported no address" 40 has_addr
PEER=$(api "/circles/$CIRCLE_ID/api/status" | python3 -c "
import sys, json
a = next(a for a in json.load(sys.stdin)['p2p']['direct_addrs'] if '/udp/' in a)
print('/ip4/127.0.0.1/udp/' + a.split('/udp/')[1])
")
echo "before the client" > "$T/ws1/before.txt"
enox1 --circle "$CIRCLE_ID" say "hello from the daemon" > /dev/null
ok "circle $CIRCLE_ID"

section "Join without files"
mkfifo "$T/say"
ENOXIAN_HOME="$D2" ENOXIAN_DEVICE_LABEL=phone \
    "$ENOX" enter "$INVITE" --dir "$T/unused" --peer "$PEER" > /dev/null
start_client
wait_for "the client never got the history" 60 said "hello from the daemon"
ok "admitted, and has the history"

section "Chat both ways, with a file edited meanwhile"
echo "hello from the phone" >&3
wait_for "the daemon never heard the client" 30 daemon_heard "hello from the phone"
ok "client → daemon"
echo "during the session" > "$T/ws1/during.txt"
enox1 --circle "$CIRCLE_ID" say "still there?" > /dev/null
wait_for "the client never heard the daemon" 30 said "still there?"
ok "daemon → client"
TASK=$(curl -sf -H "Authorization: Bearer $(cat "$D1/api.token")" \
    -H 'Content-Type: application/json' -d '{"title":"water the plants"}' \
    "http://127.0.0.1:$PORT/circles/$CIRCLE_ID/api/tasks" \
    | grep -oE '"task_id": *"[^"]+"' | cut -d'"' -f4)
[[ -n "$TASK" ]] || fail "could not create a task"
wait_for "the client never saw the task" 30 said "task $TASK"
ok "tasks reach the client too"

section "Catch up after being away"
exec 3>&-
wait "$PHONE" || fail "the client did not stop cleanly"
PHONE=""
if grep -E '^files [1-9]' "$T/client.log"; then fail "files reached the client"; fi
enox1 --circle "$CIRCLE_ID" say "while you were away" > /dev/null
start_client
wait_for "the client never caught up" 60 said "while you were away"
echo "back again" >&3
wait_for "the daemon never heard it again" 30 daemon_heard "back again"
if grep -E '^files [1-9]' "$T/client.log"; then fail "files reached the client"; fi
[[ ! -e "$T/unused/before.txt" && ! -e "$T/unused/during.txt" ]] || fail "files were written"
[[ -f "$T/ws1/before.txt" && -f "$T/ws1/during.txt" ]] || fail "the daemon lost files"
ok "messages caught up, no files on the client, the daemon's are intact"

echo; echo "All good."
