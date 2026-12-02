#!/bin/sh
# The image's health check: asks Irori's `/api/health` at the address it really listens on.
# Irori writes that address, scheme included, to `cli.url` in its data folder once it has bound
# (a wildcard bind as loopback), and deletes it when it stops. So https, a port it stepped to,
# and an address from `irori.toml` or a `command:` are all followed. Over https the certificate
# is Irori's own, so it isn't checked: this only asks whether Irori answers, on this machine.
set -eu
url="$(cat "${IRORI_DATA:-/var/lib/irori}/cli.url")"
exec curl -fsSk -o /dev/null "$url/api/health"
