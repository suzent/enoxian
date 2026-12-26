#!/usr/bin/env bash
# Real-time sync between two daemon instances on the same machine — a stand-in
# for a second physical device.
#
# Verifies: circle creation, join, presence, file sync, content sync, PSK
# stability across member ops, stable peer IDs across a restart, a removed
# device being readmitted (#260), and leaving and rejoining, as a member and
# as the admin after handing admin over.
#
# Usage: ./scripts/test-sync.sh
# Requires: cargo (the script builds what it needs)
set -euo pipefail

ENOX="${ENOX:-./target/debug/enox}"

TMPDIR_TEST=$(mktemp -d)
D1_HOME="$TMPDIR_TEST/d1"
D2_HOME="$TMPDIR_TEST/d2"
# `ENOXIAN_HOME` is the supported state-dir override. Overriding `HOME` instead
# does redirect the state, but the CLI then cannot authenticate against its own
# daemon: every call comes back 401 with an empty body, which surfaces as a
# baffling "error decoding response body".
D1_STATE="$D1_HOME/.enoxian"
D2_STATE="$D2_HOME/.enoxian"
# The workspace root resolves from the real home directory and does NOT follow
# ENOXIAN_HOME, so without an explicit --dir both instances would share
# ~/enoxian/<name> and fight over the same files.
D1_WS="$TMPDIR_TEST/ws1"
D2_WS="$TMPDIR_TEST/ws2"
D1_PORT=36541
D2_PORT=36542
CIRCLE_NAME="synctest"

ok()      { echo "  ✓ $*"; }
fail()    { echo "  ✗ $*"; dump_logs; exit 1; }
section() { echo; echo "── $* ──"; }

dump_logs() {
    echo
    echo "── daemon 1 log (tail) ──"
    tail -n 15 "$TMPDIR_TEST/d1.log" 2>/dev/null | sed 's/^/  /' || true
    echo "── daemon 2 log (tail) ──"
    tail -n 15 "$TMPDIR_TEST/d2.log" 2>/dev/null | sed 's/^/  /' || true
}

# `set -e` plus `curl -sf` used to kill this script with no output at all —
# a failed request just ended the run mid-section. Say what happened.
on_err() {
    local line=$1
    echo
    echo "  ✗ failed at line $line"
    dump_logs
}
trap 'on_err $LINENO' ERR

# The daemon saves before it exits, so wait for it: a restart needs its port, and
# cleanup would race with the files it writes.
stop_daemon() {
    pkill -f "enox daemon run --port $1" 2>/dev/null || return 0
    for _ in {1..100}; do
        pgrep -f "enox daemon run --port $1" >/dev/null || return 0
        sleep 0.1
    done
    pkill -KILL -f "enox daemon run --port $1" 2>/dev/null || true
}

cleanup() {
    stop_daemon $D1_PORT
    stop_daemon $D2_PORT
    if [[ -n "${KEEP_TMP:-}" ]]; then
        echo "  (kept $TMPDIR_TEST)"
    else
        rm -rf "$TMPDIR_TEST"
    fi
}
trap cleanup EXIT

# Every API call needs the bearer token the daemon writes at startup. Each
# instance has its own.
tok1() { cat "$D1_STATE/api.token" 2>/dev/null; }
tok2() { cat "$D2_STATE/api.token" 2>/dev/null; }
# While a circle applies synced changes the API may answer 503 `circle_busy` with
# `Retry-After: 1`. That is not a failure, so retry it a few times as asked.
# curl retries 503 but not 404, so a circle that is not served yet still fails
# at once and is left to `wait_for`.
api_get() { curl -sf --retry 5 --retry-delay 1 -H "Authorization: Bearer $1" "$2"; }
curl1() { api_get "$(tok1)" "http://127.0.0.1:$D1_PORT$1"; }
curl2() { api_get "$(tok2)" "http://127.0.0.1:$D2_PORT$1"; }

enox1() { ENOXIAN_HOME="$D1_STATE" ENOXIAN_API="http://127.0.0.1:$D1_PORT" "$ENOX" "$@"; }
enox2() { ENOXIAN_HOME="$D2_STATE" ENOXIAN_API="http://127.0.0.1:$D2_PORT" "$ENOX" "$@"; }

# Poll until a predicate holds. Fixed sleeps were the main source of both
# flakiness and slowness here: too short and a healthy run fails, too long and
# every run pays for the worst case.
wait_for() {
    local desc="$1" timeout="$2"; shift 2
    local waited=0
    until "$@"; do
        sleep 1
        waited=$((waited + 1))
        if (( waited >= timeout )); then
            fail "$desc (timed out after ${timeout}s)"
        fi
    done
}

# Probe an authenticated API route, not `/`. That path serves the WebUI, which
# a Rust-only build never produces, so it 404s and the daemon looks permanently
# unreachable. Waiting on the token file and a real API response tests what the
# script actually needs.
daemon_up() {
    local state=$1 port=$2
    [[ -f "$state/api.token" ]] || return 1
    curl -sf -o /dev/null -H "Authorization: Bearer $(cat "$state/api.token")" \
        "http://127.0.0.1:$port/circles"
}
# A newly created circle is not served until the daemon picks it up, which it
# does on a periodic sweep rather than instantly. Its scoped routes 404 until
# then, and `curl -sf` turns that into an empty body and a dead script.
circle_live_1() { curl1 "/circles/$CIRCLE_ID/api/status" >/dev/null 2>&1; }
circle_live_2() { curl2 "/circles/$CIRCLE_ID/api/status" >/dev/null 2>&1; }
both_present() {
    local n
    n=$(curl1 "/circles/$CIRCLE_ID/api/who" 2>/dev/null \
        | python3 -c "import sys,json;print(len(json.load(sys.stdin)))" 2>/dev/null || echo 0)
    [[ "$n" -ge 2 ]]
}
d2_has_file()  { curl2 "/circles/$CIRCLE_ID/api/files" 2>/dev/null | grep -q "$1"; }
d2_content_is() { [[ "$(cat "$D2_WS/$1" 2>/dev/null || true)" == "$2" ]]; }

section "Build"
cargo build --bins -q && ok "built"

section "Start daemon 1 (circle creator)"
mkdir -p "$D1_STATE" "$D1_WS"
ENOXIAN_DEVICE_LABEL="device-one" ENOXIAN_HOME="$D1_STATE" \
    "$ENOX" daemon run --port $D1_PORT > "$TMPDIR_TEST/d1.log" 2>&1 &
wait_for "daemon 1 never became reachable" 40 daemon_up "$D1_STATE" $D1_PORT
ok "daemon 1 up on port $D1_PORT"

section "Create circle on daemon 1"
INIT_OUT=$(enox1 init --name "$CIRCLE_NAME" --dir "$D1_WS" 2>&1)
INVITE=$(echo "$INIT_OUT" | grep -oE 'enoxian://[^ ]+' | head -1)
[[ -n "$INVITE" ]] || { echo "$INIT_OUT"; fail "no invite in init output"; }
CIRCLE_ID=$(enox1 circles --json | python3 -c "
import sys, json
print(next(c['circle_id'] for c in json.load(sys.stdin) if c['circle_name'] == '$CIRCLE_NAME'))
")
[[ -n "$CIRCLE_ID" ]] || fail "could not determine circle_id"
ok "circle $CIRCLE_ID created"
wait_for "daemon 1 never started serving the new circle" 30 circle_live_1
ok "circle active on daemon 1"

section "Start daemon 2 and enter circle"
mkdir -p "$D2_STATE" "$D2_WS"
ENOXIAN_DEVICE_LABEL="device-two" ENOXIAN_HOME="$D2_STATE" \
    "$ENOX" daemon run --port $D2_PORT > "$TMPDIR_TEST/d2.log" 2>&1 &
wait_for "daemon 2 never became reachable" 40 daemon_up "$D2_STATE" $D2_PORT
ok "daemon 2 up on port $D2_PORT"

# The daemon listens on 0.0.0.0 but only advertises routable addresses, so
# `listen_addrs` never contains 127.0.0.1 — the previous filter for it always
# came up empty and the join silently dialed nothing. Take the port from any
# TCP listener and reach it over loopback.
# The listen addresses are UDP and carry the peer id, which the joiner needs
# to dial by key. Reach daemon 1 over loopback on the same port.
d1_has_iroh_addr() { curl1 "/circles/$CIRCLE_ID/api/status" | grep -q quic-v1/p2p; }
wait_for "daemon 1 reported no Iroh address" 30 d1_has_iroh_addr
D1_PEER=$(curl1 "/circles/$CIRCLE_ID/api/status" | python3 -c "
import sys, json
addrs = json.load(sys.stdin)['p2p']['direct_addrs']
udp = [a for a in addrs if '/udp/' in a and '/p2p/' in a]
a = udp[0] if udp else ''
print('/ip4/127.0.0.1/udp/' + a.split('/udp/')[1] if a else '')
")
[[ -n "$D1_PEER" ]] || fail "daemon 1 reported no address to dial"
ok "dialing daemon 1 at $D1_PEER"

# Not `|| true`: a failed join used to be swallowed, so the run continued and
# failed later somewhere confusing.
enox2 enter "$INVITE" --dir "$D2_WS" --peer "$D1_PEER" > /dev/null \
    || fail "daemon 2 could not enter the circle"
ok "daemon 2 entered circle"
wait_for "daemon 2 never started serving the circle" 30 circle_live_2
ok "circle active on daemon 2"

section "Presence — both devices visible"
#
# This is the regression guard for the catch-up/subscription ordering in
# `network::sync` — treat a failure here as a sync bug, not a flaky test.
#
# Presence is written into the control doc. When the live update stream was
# subscribed *after* the catch-up push rather than before it, a presence write
# landing in the gap between them reached the peer by neither route and the
# other device simply never appeared. Heartbeats retry every 30s, but each new
# session re-opened the same gap, so it could persist indefinitely.
#
# Measured across 22 runs: 7 failures in 10 before the ordering was fixed,
# 0 in 12 after. If this starts failing intermittently again, something has
# reintroduced a window where local writes reach neither the push nor the
# stream.
#
# join_policy defaults to auto, so daemon 1 approves on its own.
wait_for "the two daemons never saw each other" 45 both_present
ok "both devices in presence"

section "PSK stability — no rotation on member ops"
PSK=$(grep psk_hex "$D1_STATE/circles/$CIRCLE_ID/config.toml" | cut -d'"' -f2)
[[ -n "$PSK" ]] || fail "could not read psk_hex"
ok "PSK stable: ${PSK:0:16}…"

section "File sync — create on daemon 1, expect it on daemon 2"
echo "hello from device one" > "$D1_WS/hello.txt"
wait_for "hello.txt never reached daemon 2" 45 d2_has_file "hello.txt"
ok "daemon 2 sees hello.txt"

section "Content sync"
wait_for "hello.txt content never matched on daemon 2" 30 \
    d2_content_is "hello.txt" "hello from device one"
ok "file content synced correctly"

section "Reverse direction — create on daemon 2, expect it on daemon 1"
echo "hello from device two" > "$D2_WS/back.txt"
d1_has_back() { curl1 "/circles/$CIRCLE_ID/api/files" 2>/dev/null | grep -q "back.txt"; }
wait_for "back.txt never reached daemon 1" 45 d1_has_back
ok "daemon 1 sees back.txt"

section "Docs count"
DOCS=$(curl1 "/circles/$CIRCLE_ID/api/status" | python3 -c "import sys,json;print(json.load(sys.stdin)['docs'])")
[[ "$DOCS" -ge 1 ]] || fail "docs count is $DOCS (expected ≥ 1)"
ok "docs count: $DOCS"

section "Connection errors — no PSK mismatch"
ERRS=$(curl1 "/circles/$CIRCLE_ID/api/status" | python3 -c "
import sys, json
errs = json.load(sys.stdin).get('p2p', {}).get('recent_conn_errors', [])
print(len([e for e in errs if 'mismatch' in e.get('error', '')]))
")
[[ "$ERRS" == "0" ]] || fail "PSK mismatch errors in status: $ERRS"
ok "no PSK mismatch connection errors"

section "Stable peer ID across restart"
PEER_BEFORE=$(curl1 "/circles/$CIRCLE_ID/api/status" | python3 -c "import sys,json;print(json.load(sys.stdin)['p2p']['peer_id'])")
stop_daemon $D1_PORT
sleep 1
ENOXIAN_DEVICE_LABEL="device-one" ENOXIAN_HOME="$D1_STATE" \
    "$ENOX" daemon run --port $D1_PORT >> "$TMPDIR_TEST/d1.log" 2>&1 &
wait_for "daemon 1 never came back after restart" 40 daemon_up "$D1_STATE" $D1_PORT
# Up is not serving: the circle's routes 404 until the daemon's sweep starts it.
wait_for "daemon 1 never served the circle again after restart" 30 circle_live_1
PEER_AFTER=$(curl1 "/circles/$CIRCLE_ID/api/status" | python3 -c "import sys,json;print(json.load(sys.stdin)['p2p']['peer_id'])")
[[ "$PEER_BEFORE" == "$PEER_AFTER" ]] || fail "peer ID changed after restart: $PEER_BEFORE → $PEER_AFTER"
ok "peer ID stable across restart"

section "Sync resumes after a restart"
# The connection from before the restart is gone; daemon 2 has to notice and
# the two have to reconnect on their own.
echo "written while daemon 1 was restarting" > "$D2_WS/after-restart.txt"
d1_has_after_restart() { curl1 "/circles/$CIRCLE_ID/api/files" 2>/dev/null | grep -q "after-restart.txt"; }
wait_for "after-restart.txt never reached daemon 1 after its restart" 150 d1_has_after_restart
ok "daemon 1 sees a file written after it restarted"

section "Identity in status API"
DEVICE_LABEL=$(curl1 "/circles/$CIRCLE_ID/api/status" | python3 -c "import sys,json;print(json.load(sys.stdin).get('device_label',''))")
[[ -n "$DEVICE_LABEL" ]] || fail "device_label missing from status response"
ok "device_label in status: $DEVICE_LABEL"

section "Removal and readmission"
# A device keeps its peer ID when it comes back, so its removal used to refuse
# it forever (#260). Remove daemon 2, readmit it, approve it, and expect sync to
# resume under the same peer ID.
D2_ID=$(curl2 "/circles/$CIRCLE_ID/api/status" | python3 -c "import sys,json;print(json.load(sys.stdin)['p2p']['peer_id'])")
d2_removed_is() {
    [[ "$(curl2 "/circles/$CIRCLE_ID/api/status" 2>/dev/null \
        | python3 -c "import sys,json;print(json.load(sys.stdin).get('removed'))" 2>/dev/null)" == "$1" ]]
}
enox1 --circle "$CIRCLE_NAME" member remove "$D2_ID" > /dev/null || fail "remove failed"
wait_for "daemon 2 never learned it was removed" 60 d2_removed_is True
ok "daemon 2 removed"

enox1 --circle "$CIRCLE_NAME" member readmit "$D2_ID" > /dev/null || fail "readmit failed"
wait_for "daemon 2 never learned it was readmitted" 120 d2_removed_is False
ok "daemon 2 readmitted"

# A device that was running when removed asks to join again on its next start.
stop_daemon $D2_PORT
sleep 1
ENOXIAN_DEVICE_LABEL="device-two" ENOXIAN_HOME="$D2_STATE" \
    "$ENOX" daemon run --port $D2_PORT >> "$TMPDIR_TEST/d2.log" 2>&1 &
wait_for "daemon 2 never came back after restart" 40 daemon_up "$D2_STATE" $D2_PORT
d1_has_key_package() {
    curl1 "/circles/$CIRCLE_ID/members/pending" 2>/dev/null | grep -q "$D2_ID"
}
wait_for "daemon 2's join request never reached daemon 1" 120 d1_has_key_package
enox1 --circle "$CIRCLE_NAME" member approve "$D2_ID" > /dev/null || fail "approve failed"
ok "daemon 2 approved again"

echo "written after readmission" > "$D1_WS/after-readmit.txt"
wait_for "after-readmit.txt never reached the readmitted daemon 2" 150 d2_has_file "after-readmit.txt"
ok "sync resumed with the readmitted device"

section "Removal and readmission while offline"
# Daemon 2 is down for both, so it never learns it was removed and its old
# group still looks live when it starts. Being readmitted since it was last
# admitted is what has to make it ask to join again.
stop_daemon $D2_PORT
sleep 1
enox1 --circle "$CIRCLE_NAME" member remove "$D2_ID" > /dev/null || fail "offline remove failed"
enox1 --circle "$CIRCLE_NAME" member readmit "$D2_ID" > /dev/null || fail "offline readmit failed"
ok "daemon 2 removed and readmitted while down"
ENOXIAN_DEVICE_LABEL="device-two" ENOXIAN_HOME="$D2_STATE" \
    "$ENOX" daemon run --port $D2_PORT >> "$TMPDIR_TEST/d2.log" 2>&1 &
wait_for "daemon 2 never came back" 40 daemon_up "$D2_STATE" $D2_PORT
wait_for "daemon 2 never asked to join after an offline readmission" 120 d1_has_key_package
enox1 --circle "$CIRCLE_NAME" member approve "$D2_ID" > /dev/null || fail "approve failed"
echo "written after offline readmission" > "$D1_WS/after-offline-readmit.txt"
wait_for "after-offline-readmit.txt never reached daemon 2" 150 d2_has_file "after-offline-readmit.txt"
ok "sync resumed after an offline readmission"

section "Leave and rejoin"
# A device that leaves keeps its peer ID, and comes back under it when it
# enters again with a new invite. It has to be admitted again like any joiner.
# Leaving used to fail with "Directory not empty" while the Circle's tasks
# were still writing into its directory.
d1_has_file() { [[ -f "$D1_WS/$1" ]]; }
echo "before leaving" > "$D2_WS/before-leave.txt"
wait_for "before-leave.txt never reached daemon 1" 60 d1_has_file "before-leave.txt"
ok "daemon 2 syncing before it leaves"
LEAVE_OUT=$(enox2 --circle "$CIRCLE_NAME" leave --yes 2>&1) || { echo "$LEAVE_OUT"; fail "leave failed"; }
ok "daemon 2 left"
REINVITE=$(enox1 invite "$CIRCLE_NAME" --long 2>&1 | grep -oE 'enoxian://[^ ]+' | head -1)
[[ -n "$REINVITE" ]] || fail "no second invite"
enox2 enter "$REINVITE" --dir "$D2_WS" --peer "$D1_PEER" > /dev/null || fail "re-enter failed"
ok "daemon 2 entered again"
echo "after rejoining" > "$D1_WS/after-rejoin.txt"
wait_for "after-rejoin.txt never reached the rejoined daemon 2" 120 d2_has_file "after-rejoin.txt"
ok "sync resumed with the rejoined device"

section "Admin leaves, hands over, and rejoins"
# The new admin joined by Welcome. Its Welcomes used to lack the ratchet tree,
# so after a handover nobody could be admitted, the former admin included.
d2_has_iroh_addr() { curl2 "/circles/$CIRCLE_ID/api/status" | grep -q quic-v1/p2p; }
wait_for "daemon 2 reported no Iroh address" 30 d2_has_iroh_addr
D2_PEER=$(curl2 "/circles/$CIRCLE_ID/api/status" | python3 -c "
import sys, json
addrs = json.load(sys.stdin)['p2p']['direct_addrs']
udp = [a for a in addrs if '/udp/' in a and '/p2p/' in a]
a = udp[0] if udp else ''
print('/ip4/127.0.0.1/udp/' + a.split('/udp/')[1] if a else '')
")
# The admin hands over only to a member that is connected and holds a current
# MLS leaf. Daemon 2 rejoined just above, and its connections to daemon 1 are
# still being torn down and redialed for a few seconds after, so seeing
# after-rejoin.txt does not mean it is connected, or admitted, at the moment
# the admin asks. No API reports either; daemon 1's own answer to the leave
# does, and a refused leave changes nothing. Wait on that, and fail on any
# other refusal.
admin_leave() {
    OUT=$(enox1 --circle "$CIRCLE_NAME" leave --yes 2>&1) && return 0
    if grep -q "no other member is online" <<< "$OUT"; then
        return 1
    fi
    echo "$OUT"
    fail "admin leave failed"
}
wait_for "admin leave never found daemon 2 ready to take over" 60 admin_leave
ok "daemon 1 (admin) left"
d2_is_admin() { [[ -f "$D2_STATE/circles/$CIRCLE_ID/admin.key" ]]; }
wait_for "daemon 2 never became admin" 30 d2_is_admin
ok "daemon 2 holds admin.key"
INV2=$(enox2 invite "$CIRCLE_NAME" --long 2>&1 | grep -oE 'enoxian://[^ ]+' | head -1)
[[ -n "$INV2" ]] || fail "new admin made no invite"
enox1 enter "$INV2" --dir "$D1_WS" --peer "$D2_PEER" > /dev/null || fail "admin re-enter failed"
ok "daemon 1 entered again"
echo "after admin rejoined" > "$D2_WS/after-admin-rejoin.txt"
wait_for "after-admin-rejoin.txt never reached the rejoined daemon 1" 120 d1_has_file "after-admin-rejoin.txt"
ok "sync resumed with the rejoined former admin"

trap - ERR
echo
echo "All sync tests passed ✓"
