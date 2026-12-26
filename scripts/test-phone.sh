#!/usr/bin/env bash
# The phone apps' core (`enoxian-mobile`), driven without a screen by its
# `phone` example, against a real daemon and pairing server.
#
# Verifies: a phone joins with an invite under a name of its own, is paired with
# four words and becomes one of the user's devices, takes a Circle offered to it
# afterwards, chats both ways, catches up after being away, and leaves.
#
# Usage: ./scripts/test-phone.sh
set -euo pipefail

ENOX="${ENOX:-./target/debug/enox}"
CLIENT="${CLIENT:-./target/debug/examples/phone}"
T=$(mktemp -d)
D1="$T/desktop"
D2="$T/phone"
PORT="${PORT:-36571}"
PAIR_PORT="${PAIR_PORT:-36572}"
PIDS=()
PHONE=""

ok()      { echo "  ✓ $*"; }
section() { echo; echo "── $* ──"; }
fail() {
    echo "  ✗ $*"
    for log in daemon phone link; do
        echo; echo "── $log (tail) ──"; tail -n 20 "$T/$log.log" 2>/dev/null || true
    done
    exit 1
}
trap 'fail "failed at line $LINENO"' ERR
cleanup() {
    for pid in "$PHONE" "${PIDS[@]}"; do
        [[ -n "$pid" ]] && kill "$pid" 2>/dev/null || true
    done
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
    local path="$1"; shift
    curl -sf --retry 5 --retry-delay 1 -H "Authorization: Bearer $(cat "$D1/api.token")" \
        -H 'Content-Type: application/json' "$@" "http://127.0.0.1:$PORT$path"
}
json() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)"; }
shows() { grep -qE "$1" "$T/phone.log"; }
heard() { api "/circles/$CIRCLE/api/chat" | grep -qF "$1"; }
start_phone() {
    : > "$T/phone.log"
    "$CLIENT" "$D2" < "$T/say" > "$T/phone.log" 2>&1 &
    PHONE=$!
    exec 3> "$T/say"
}
stop_phone() {
    exec 3>&-
    wait "$PHONE" || fail "the phone did not stop cleanly"
    PHONE=""
}
new_circle() {
    enox1 init --name "$1" --dir "$T/$1" > /dev/null
    api /circles | json "next(c['circle_id'] for c in (d['circles'] if isinstance(d, dict) else d) if c['circle_name'] == '$1')"
}

section "Build"
if [[ "$ENOX" == ./target/debug/enox ]]; then cargo build --bins -q; fi
if [[ "$CLIENT" == ./target/debug/examples/phone ]]; then
    cargo build -q -p enoxian-mobile --example phone
fi
ok "built"

section "Start a desktop and a pairing server"
mkdir -p "$D1"
ENOXIAN_HOME="$T/server" "$ENOX" bootstrap serve --port "$PAIR_PORT" > "$T/server.log" 2>&1 &
PIDS+=($!)
ENOXIAN_HOME="$D1" \
    "$ENOX" daemon run --port "$PORT" > "$T/daemon.log" 2>&1 &
PIDS+=($!)
up() { [[ -f "$D1/api.token" ]] && api /circles > /dev/null; }
wait_for "the daemon never became reachable" 40 up
enox1 identity set-label desktop > /dev/null
api /api/identity/create-user -d '{"user_handle":"suzy"}' > /dev/null
CIRCLE=$(new_circle work)
has_addr() { api "/circles/$CIRCLE/api/status" | grep -q quic-v1/p2p; }
wait_for "the daemon reported no address" 40 has_addr
# Short ones, held by the server started above.
invite() { enox1 invite "$CIRCLE" --rendezvous "127.0.0.1:$PAIR_PORT" 2>&1 | grep -oE 'enoxian://[^ ]+' | head -1; }
enox1 --circle "$CIRCLE" say "hello from the desktop" > /dev/null
ok "Circle $CIRCLE"

section "Join with an invite"
mkfifo "$T/say"
start_phone
echo "name visitor" >&3
echo "join $(invite)" >&3
wait_for "the phone was never let in" 60 shows "circle $CIRCLE Member .*connected=1"
wait_for "the phone never got the history" 30 shows "message #general suzy mine=false .*hello from the desktop"
echo "say $CIRCLE hello from the phone" >&3
wait_for "the desktop never heard the phone" 30 heard "hello from the phone"
ok "admitted, has the history, chats both ways"

section "Pair with four words"
mkfifo "$T/answer"
enox1 link --server "127.0.0.1:$PAIR_PORT" --no-default-server --preset chat \
    < "$T/answer" > "$T/link.log" 2>&1 &
LINK=$!
exec 4> "$T/answer"
has_code() { grep -qE 'enox link [a-z]+ [a-z]+ [a-z]+ [a-z]+' "$T/link.log"; }
wait_for "no code" 20 has_code
echo "pair 127.0.0.1:$PAIR_PORT $(grep -oE 'enox link [a-z]+ [a-z]+ [a-z]+ [a-z]+' "$T/link.log" | cut -d' ' -f3-)" >&3
has_number() { grep -q 'Confirmation number' "$T/link.log" && shows '^number '; }
wait_for "no confirmation number" 40 has_number
[[ "$(grep -oE 'number: *[0-9-]+' "$T/link.log" | grep -oE '[0-9-]+$')" == \
   "$(grep -oE '^number [0-9-]+' "$T/phone.log" | cut -d' ' -f2)" ]] || fail "the numbers differ"
echo y >&4
exec 4>&-
wait "$LINK" || fail "enox link failed"
wait_for "the phone was not linked" 40 shows "^paired .*failed=0 linked=true as suzy"
enox1 identity devices | grep -q 'Test-Phone' || fail "the desktop does not list the phone"
# The invites that come with pairing carry no address, only relays.
echo "join $(invite)" >&3
wait_for "the desktop is not recognised as the user's" 90 shows "message #general suzy mine=true .*hello from the desktop"
ok "same number on both, listed as one of suzy's devices"

section "Take a Circle offered to it"
LATER=$(new_circle later)
offer() {
    local key
    key=$(api /api/identity/devices | json "next(x['device_key'] for x in d['devices'] if x['name'] == 'Test-Phone' and x['reachable'])") || return 1
    api /api/identity/devices/offer -d "{\"device_key\":\"$key\",\"circle_id\":\"$LATER\"}" > /dev/null
}
wait_for "the offer could not be made" 90 offer
wait_for "the phone never took the offer" 60 shows "circle $LATER "
ok "entered by itself"

section "Catch up after being away"
stop_phone
enox1 --circle "$CIRCLE" say "while you were away" > /dev/null
start_phone
wait_for "the phone never caught up" 60 shows "while you were away"
[[ ! -e "$D2/circles/$CIRCLE/workspace" ]] || fail "files were written"
ok "caught up, and keeps no files"

section "Leave"
echo "leave $CIRCLE" >&3
wait_for "the phone never left" 30 shows "^left"
[[ ! -e "$D2/circles/$CIRCLE" ]] || fail "the Circle is still on the phone"
sleep 1
stop_phone
ok "nothing of it is left"

echo; echo "All good."
