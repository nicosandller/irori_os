#!/bin/sh
# Starts Irori as the unprivileged `irori` user, whoever started the container.
#
# Home Assistant starts an app as root, with its data folder (`/data`) owned by root; compose's
# named volume starts out owned by `irori`. Run as root, this gives Irori whatever in its data and
# config folders isn't Irori's yet (a first start, or files a backup restore put back as root),
# then drops to `irori` before Irori runs. Run as anyone else (`--user`), it changes nothing and
# starts Irori as that user.
set -eu

if [ "$(id -u)" = "0" ]; then
    for dir in "${IRORI_DATA:-}" "${IRORI_CONFIG:-}"; do
        [ -n "$dir" ] || continue
        mkdir -p "$dir"
        # Only what isn't Irori's: a home that already is costs one walk of its folder.
        find "$dir" \( ! -user irori -o ! -group irori \) -exec chown -h irori:irori {} +
    done
    exec setpriv --reuid=irori --regid=irori --init-groups /usr/local/bin/irori "$@"
fi
exec /usr/local/bin/irori "$@"
