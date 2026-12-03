#!/usr/bin/env bash
# Smoke-tests a running irori server. Used by CI and by `dev/pi smoke`.
#
#   dev/smoke-test.sh [BASE_URL] [TIMEOUT_SECONDS]
#
# Waits for /api/health, checks the database is in WAL mode, checks `/` serves the UI when the
# `ui` feature is compiled in (and a 404 when it isn't), that the official extensions catalog
# lists Demo and ESPHome even when none are installed, and that the instance's own log carries
# the lines this boot logged.
#
# It also makes a room called "Smoke test room" and removes it again, which is the only way to
# prove the server can actually write its config directory (a permissions problem shows up
# nowhere else). Against your own instance that means one room appears and disappears.
#
# A home that has its owner is locked, and this script has no password: there it checks health,
# the page, and that the lock holds, and stops.
#
# A home with no owner answers only to its setup code (docs/specs/api.md §1.1). Give it as
# IRORI_SETUP_CODE, or the file that holds it as IRORI_SETUP_CODE_FILE (read once the server
# answers). Without one, the script checks that the home refuses a caller with no code, and stops.
set -euo pipefail

base_url="${1:-http://127.0.0.1:8480}"
timeout="${2:-30}"

fail() {
  echo "FAIL: $*" >&2
  exit 1
}

health=""
deadline=$((SECONDS + timeout))
until health="$(curl -fsS --max-time 2 "$base_url/api/health" 2>/dev/null)"; do
  ((SECONDS < deadline)) || fail "no healthy response from $base_url/api/health within ${timeout}s"
  sleep 0.2
done
echo "health: $health"

grep -q '"status":"ok"' <<<"$health" || fail "status is not ok"
grep -q '"journal_mode":"wal"' <<<"$health" || fail "database is not in WAL mode"

index="$(curl -sS --max-time 5 -o /dev/null -w '%{http_code} %{content_type}' "$base_url/")"
if grep -q '"features":\[[^]]*"ui"' <<<"$health"; then
  [[ "$index" == "200 text/html"* ]] || fail "expected the UI at / (got: $index)"
  # Which page: the Leptos app when the binary was built after `cargo xtask ui`, the placeholder
  # in crates/irori/assets/ otherwise. Both are a served UI, so neither is a failure here.
  page="$(curl -sS --max-time 5 "$base_url/")"
  if grep -q 'irori-ui' <<<"$page"; then
    echo "ui: the Leptos app ($index)"
  else
    echo "ui: the placeholder page, built without \`cargo xtask ui\` ($index)"
  fi
else
  [[ "$index" == 404* ]] || fail "expected 404 at / in a build without the ui feature (got: $index)"
  echo "ui: not compiled in, / returns 404 as expected"
fi

# A home whose owner has been set up asks who is there, and answers nothing else to a caller
# with no session. That is the home doing its job, not a failure: a fresh instance (CI, a wiped
# volume) is open and gets every check below, a lived-in one gets the checks above and says so.
# Checked with the sign-in page's own question, which is open to anyone.
session="$(curl -fsS --max-time 2 "$base_url/api/session" 2>/dev/null)" || \
  fail "can't ask whether the home is locked"
if grep -q '"locked":true' <<<"$session"; then
  refused="$(curl -sS -o /dev/null -w '%{http_code}' --max-time 2 "$base_url/api/home")"
  [[ "$refused" == 401 ]] || fail "a locked home answered $refused to a caller with no session"
  echo "locked: the home asks who is there, and refuses a caller with no session"
  echo "smoke test passed (the catalog, log and config checks need an open home; skipped)"
  exit 0
fi

code="${IRORI_SETUP_CODE:-}"
if [[ -z "$code" && -n "${IRORI_SETUP_CODE_FILE:-}" && -r "$IRORI_SETUP_CODE_FILE" ]]; then
  code="$(tr -d '[:space:]' <"$IRORI_SETUP_CODE_FILE")"
fi
refused="$(curl -sS -o /dev/null -w '%{http_code}' --max-time 2 "$base_url/api/home")"
[[ "$refused" == 401 ]] || fail "a home with no owner answered $refused to a caller with no setup code"
refused="$(curl -sS -o /dev/null -w '%{http_code}' --max-time 2 \
  -H 'x-irori-setup-code: AAAA-AAAA-AAAA' "$base_url/api/home")"
[[ "$refused" == 401 ]] || fail "a home with no owner answered $refused to a wrong setup code"
echo "open: the home refuses a caller without its setup code"
if [[ -z "$code" ]]; then
  echo "smoke test passed (the catalog, log and config checks need the setup code; skipped)"
  exit 0
fi
# Every request from here on carries it.
curl() { command curl -H "x-irori-setup-code: $code" "$@"; }

catalog="$(curl -fsS --max-time 2 "$base_url/api/catalog" 2>/dev/null)" || \
  fail "can't read the official extensions catalog"
grep -q '"id":"demo"' <<<"$catalog" || fail "catalog is missing demo: $catalog"
grep -q '"id":"esphome"' <<<"$catalog" || fail "catalog is missing esphome: $catalog"
echo "extensions: official catalog lists demo and esphome"

# The instance's own log, read the way the Settings page reads it. The only check that the log
# writer really keeps what `tracing` writes: the unit tests put lines in that buffer by hand, so
# nothing else would notice if the tee stopped being wired up.
log="$(curl -fsS --max-time 2 "$base_url/api/system/log" 2>/dev/null)" || \
  fail "can't read the system log"
grep -q 'irori is ready' <<<"$log" || fail "the system log doesn't carry what Irori logged: $log"
echo "log: the system log carries this boot's own lines"

# The config directory: a room can be made, is listed, and can be removed again. Writing is the
# part worth testing — a read-only or missing directory fails here and nowhere else.
room="$(curl -fsS --max-time 5 -X POST "$base_url/api/areas" \
  -H 'content-type: application/json' -d '{"name":"Smoke test room"}')" ||
  fail "couldn't make a room: is the config directory writable?"
# Its id is whatever the server chose: against an instance that already has one (a persistent
# home, or an earlier run of this script that didn't finish) it will be smoke_test_room_2. Take
# it from the answer rather than assuming, or the room is made and then never cleaned up.
room_id="$(sed -n 's/.*"id":"\([^"]*\)".*/\1/p' <<<"$room")"
[[ -n "$room_id" ]] || fail "unexpected answer making a room: $room"
# From here on the room exists, so every exit has to remove it.
trap 'curl -fsS --max-time 5 -o /dev/null -X DELETE "$base_url/api/areas/$room_id" || true' EXIT

areas="$(curl -fsS --max-time 5 "$base_url/api/areas")" || fail "can't list rooms"
grep -q "\"id\":\"$room_id\"" <<<"$areas" || fail "the room wasn't listed: $areas"

curl -fsS --max-time 5 -o /dev/null -X DELETE "$base_url/api/areas/$room_id" ||
  fail "couldn't remove the room again"
trap - EXIT
areas="$(curl -fsS --max-time 5 "$base_url/api/areas")" || fail "can't list rooms"
grep -q "\"id\":\"$room_id\"" <<<"$areas" && fail "the room is still there: $areas"
echo "config: a room was made, listed, and removed ($room_id)"

echo "smoke test passed"
