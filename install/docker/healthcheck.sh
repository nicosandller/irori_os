#!/bin/sh
# The image's health check: asks Irori's `/api/health` on the port it was told to listen on,
# over https when `IRORI_TLS` is on (Irori's own certificate, so it isn't checked: this only asks
# whether Irori answers, on this machine). Set `IRORI_BIND_FALLBACK` equal to `IRORI_BIND`, as the
# compose file and the Home Assistant app do: a port Irori stepped away from would answer nothing.
set -eu
port="${IRORI_BIND##*:}"
if [ "${IRORI_TLS:-false}" = "true" ]; then
    exec curl -fsSk -o /dev/null "https://127.0.0.1:$port/api/health"
fi
exec curl -fsS -o /dev/null "http://127.0.0.1:$port/api/health"
