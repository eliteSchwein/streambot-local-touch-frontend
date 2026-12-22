#!/bin/bash
# Installs the Streambot Touch kiosk without cloning the repository:
#
#   curl -fsSL https://raw.githubusercontent.com/eliteSchwein/streambot-local-touch-frontend/main/scripts/install-remote.sh | bash
#
# Options go to install.sh, e.g. `... | bash -s -- --yes --config_path=/path/to/streambot-touch.cfg`.

set -euo pipefail

REPOSITORY="${STREAMBOT_TOUCH_REPOSITORY:-eliteSchwein/streambot-local-touch-frontend}"
BRANCH="${STREAMBOT_TOUCH_BRANCH:-main}"
RAW_BASE="https://raw.githubusercontent.com/${REPOSITORY}/${BRANCH}/scripts"

TEMP_DIR="$(mktemp -d)"

cleanup() {
    rm -rf "$TEMP_DIR"
}
trap cleanup EXIT

files=(
    install.sh
    install-matugen.sh
    generateService.sh
    StreambotTouch.service
    installLabwcConfig.sh
    installNetworkManagerPolkit.sh
    installPowerPolkit.sh
    installWireplumberBluetoothConfig.sh
)

echo "Downloading Streambot Touch installer..."

for file in "${files[@]}"; do
    curl -fsSL "${RAW_BASE}/${file}" -o "${TEMP_DIR}/${file}"
    chmod +x "${TEMP_DIR}/${file}"
done

# `curl | bash` uses stdin for this script, so the questions are read from the terminal.
if [[ -r /dev/tty ]] && { : </dev/tty; } 2>/dev/null; then
    "${TEMP_DIR}/install.sh" "$@" </dev/tty
else
    "${TEMP_DIR}/install.sh" "$@" </dev/null
fi
