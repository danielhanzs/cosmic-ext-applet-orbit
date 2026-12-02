#!/bin/sh
# Build and install for the current user (default) or under another prefix:
#   ./install.sh            -> ~/.local
#   sudo ./install.sh /usr  -> system wide
set -e
prefix="${1:-$HOME/.local}"
id=io.github.danielhanzs.CosmicExtAppletOrbit
bin=cosmic-ext-applet-orbit
cd "$(dirname "$0")"
cargo build --release
install -Dm0755 "target/release/$bin" "$prefix/bin/$bin"
mkdir -p "$prefix/share/applications"
sed "s|@bindir@|$prefix/bin|" "data/$id.desktop.in" > "$prefix/share/applications/$id.desktop"
for icon in data/icons/scalable/apps/*.svg; do install -Dm0644 "$icon" "$prefix/share/icons/hicolor/scalable/apps/$(basename "$icon")"; done
install -Dm0644 "data/$id.metainfo.xml" "$prefix/share/metainfo/$id.metainfo.xml"

# COSMIC keeps running the old binary until the panel restarts the applet.
user="${SUDO_USER:-$(id -un)}"
home=$(getent passwd "$user" | cut -d: -f6)
# (pgrep -x can't be used: the name is longer than the 15 characters it sees.)
running() { pgrep -u "$user" -f "^[^ ]*/$bin( |\$)" >/dev/null; }
# Back within 10 seconds?
comes_back() {
    i=0
    while [ $i -lt 20 ]; do
        sleep 0.5
        running && return 0
        i=$((i + 1))
    done
    return 1
}
in_panel() { grep -qs "$id" "$home"/.config/cosmic/com.system76.CosmicPanel*/v1/plugins_*; }

if pkill -u "$user" -f "^[^ ]*/$bin( |\$)"; then
    # The panel respawns it from the new install. Builds from before
    # Orbit exited with a code on SIGTERM aren't always respawned, though,
    # so check, and restart the panel itself if it didn't come back.
    if comes_back; then
        echo "Installed and restarted the running applet."
        exit 0
    fi
    # One started by hand: not the panel's to bring back.
    if ! in_panel; then
        echo "Installed. Add \"Orbit\" in Settings > Desktop > Panel > Applets."
        exit 0
    fi
elif ! in_panel; then
    echo "Installed. Add \"Orbit\" in Settings > Desktop > Panel > Applets."
    exit 0
fi
# Added to the panel but not running: cosmic-session restarts the panel,
# and the panel starts its applets afresh.
pkill -u "$user" -x cosmic-panel || true
if comes_back; then
    echo "Installed and restarted the panel."
else
    echo "Installed. Log out and back in to load the new version."
fi
