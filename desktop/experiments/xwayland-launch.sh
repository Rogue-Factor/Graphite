#!/bin/sh
# Optional workaround tested on KDE Wayland with an AMD RX 7800 XT.
set -eu
if [ "$#" -eq 0 ]; then
    echo "Usage: $0 /path/to/graphite [arguments...]" >&2
    exit 2
fi
if [ -n "$DISPLAY" ] && [ -n "$WAYLAND_DISPLAY" ]; then
    unset WAYLAND_DISPLAY
    export XDG_SESSION_TYPE=x11
    export AMD_DEBUG="${AMD_DEBUG:+$AMD_DEBUG,}nodcc"
    export RADV_DEBUG="${RADV_DEBUG:+$RADV_DEBUG,}nodcc"
fi
exec "$@"
