#!/usr/bin/env bash
# Installs Tube Foundry for the current user.
#   bash install.sh               install (the first time, it starts with copies of your Jwala Rebuild settings and recordings)
#   bash install.sh --uninstall   remove (your settings, presets and recordings stay)
set -euo pipefail
cd "$(dirname "$0")"
bin="$HOME/.local/bin"; apps="$HOME/.local/share/applications"; icons="$HOME/.local/share/icons/hicolor"
sizes="16 24 32 48 64 128 256 512"
refresh() {
    command -v update-desktop-database >/dev/null && update-desktop-database "$apps" 2>/dev/null || true
    for k in kbuildsycoca6 kbuildsycoca5; do command -v $k >/dev/null && { $k >/dev/null 2>&1 || true; break; }; done
    return 0
}
if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$bin/tube-foundry" "$apps/tube-foundry.desktop"
    for n in $sizes; do rm -f "$icons/${n}x${n}/apps/tube-foundry.png"; done
    refresh
    echo "Tube Foundry removed. Your settings, presets and recordings are still there."
    exit 0
fi
command -v pw-jack >/dev/null || { echo "pw-jack is missing. Install it first: sudo apt install pipewire-jack"; exit 1; }
if pgrep -x tube-foundry >/dev/null; then echo "Tube Foundry is open. Close it, then run this again."; exit 1; fi

# the first time only: copies of what Jwala Rebuild kept; the originals are not touched
conf="${XDG_CONFIG_HOME:-$HOME/.config}"; old="$conf/Jwala Rebuild"; new="$conf/Tube Foundry"
music="$HOME/Music"; [ -d "$music" ] || music="$HOME"
takes_old="$music/Jwala Recordings"; takes_new="$music/Tube Foundry Recordings"
if [ -d "$old" ] && [ ! -e "$new" ]; then
    if [ -d "$takes_old" ] && [ ! -e "$takes_new" ]; then
        echo "Copying your recordings..."
        rm -rf "$takes_new.part"; cp -a "$takes_old" "$takes_new.part"; mv "$takes_new.part" "$takes_new"
    fi
    rm -rf "$new.part"; cp -a "$old" "$new.part"
    [ -f "$new.part/jwala-rs.json" ] && mv "$new.part/jwala-rs.json" "$new.part/tube-foundry.json"
    # the open song plays the copies, so that the old folder isn't needed any more
    [ -f "$new.part/recorder.json" ] && [ -d "$takes_new" ] && sed -i 's#/Jwala Recordings/#/Tube Foundry Recordings/#g' "$new.part/recorder.json"
    mv "$new.part" "$new"
    echo "Your settings, presets and recordings were copied from Jwala Rebuild."
fi

install -Dm755 tube-foundry "$bin/tube-foundry"
for n in $sizes; do install -Dm644 "icons/tube-foundry_$n.png" "$icons/${n}x${n}/apps/tube-foundry.png"; done
mkdir -p "$apps"
cat > "$apps/tube-foundry.desktop" <<D
[Desktop Entry]
Type=Application
Name=Tube Foundry
GenericName=Guitar Amp Simulator
Comment=Guitar amps, effects and an eight-track recorder
Exec=pw-jack "$bin/tube-foundry"
Icon=tube-foundry
Terminal=false
Categories=AudioVideo;Audio;Music;
Keywords=guitar;amp;amplifier;effects;recorder;
StartupWMClass=TubeFoundry
D
refresh
echo "Installed. Open \"Tube Foundry\" from the menu."
