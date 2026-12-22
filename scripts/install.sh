#!/bin/bash
set -e

green=$(echo -en "\e[92m")
yellow=$(echo -en "\e[93m")
red=$(echo -en "\e[91m")
cyan=$(echo -en "\e[96m")
default=$(echo -en "\e[39m")

SCRIPTPATH="$( cd "$(dirname "$0")" >/dev/null 2>&1 ; pwd -P )"

MCSERVICENAME="streambottouch"
MCCONFIGFILE="/home/$(whoami)/.config/streambot/streambot-touch.cfg"
ASSUME_YES=0

status_msg(){ echo; echo -e "${yellow}###### $1${default}"; }
ok_msg(){ echo -e "${green}>>>>>> $1${default}"; }
warn_msg(){ echo -e "${red} $1${default}"; }
title_msg(){ echo -e "${cyan}$1${default}"; }

for ARGUMENT in "$@"; do
  KEY=$(echo "$ARGUMENT" | cut -f1 -d=)
  VALUE=$(echo "$ARGUMENT" | cut -f2- -d=)

  case "$KEY" in
    --yes|-y)
      ASSUME_YES=1
      ;;
    --config_path|--app_config)
      MCCONFIGFILE="${VALUE}"
      ;;
    --service_suffix)
      MCSERVICENAME="${MCSERVICENAME}_${VALUE}"
      ;;
  esac
done

if [[ ${UID} == '0' ]]; then
  warn_msg "You can't run this script as root!"
  exit 1
fi

check_distribution() {
  status_msg "Check Debian version"

  if [[ ! -r /etc/os-release ]]; then
    warn_msg "Unable to detect the operating system."
    exit 1
  fi

  . /etc/os-release

  if [[ "${ID:-}" != "debian" ]]; then
    warn_msg "Streambot Touch currently only supports Debian."
    exit 1
  fi

  if [[ "${VERSION_CODENAME:-}" != "trixie" ]]; then
    warn_msg "Streambot Touch requires Debian 13 (Trixie)."
    warn_msg "Detected: ${PRETTY_NAME:-unknown}"
    exit 1
  fi

  ok_msg "Debian 13 (Trixie) detected"
}

questions() {
  title_msg "Welcome to the Streambot Touch kiosk installer."

  config_file=""

  # The installer may run as `curl ... | bash`: questions are read from the terminal, not from stdin.
  if [[ "$ASSUME_YES" != 1 && -r /dev/tty ]] && { : </dev/tty; } 2>/dev/null; then
    status_msg "Please enter your Streambot Touch config file"
    read -r -p "$cyan Config file (leave empty for $MCCONFIGFILE): $default" config_file </dev/tty
  fi

  if [[ "$config_file" != "" ]]; then
    MCCONFIGFILE="$config_file"
  fi

  ok_msg "Streambot Touch config file set: $MCCONFIGFILE"
}

setup_apt_dependencies() {
  status_msg "Install APT bootstrap dependencies"

  sudo apt update

  sudo apt-get -y install --no-install-recommends \
    ca-certificates \
    curl \
    debian-archive-keyring \
    gpg
}

setup_custom_apt_repo() {
  status_msg "Enable tludwig dev repo"

  curl -fsSL https://apt.tludwig.dev/install.sh | sh

  sudo apt update
}

install_packages() {
  status_msg "Install kiosk dependencies"

  sudo apt-get -y install --no-install-recommends \
    labwc \
    dbus-user-session \
    seatd \
    network-manager \
    bluez \
    pipewire \
    pipewire-pulse \
    wireplumber \
    libspa-0.2-bluetooth \
    iproute2 \
    libgl1-mesa-dri \
    libegl-mesa0 \
    libgles2 \
    wtype \
    python3

  status_msg "Install Streambot Touch"

  local package="${STREAMBOT_TOUCH_DEB:-streambot-touch}"
  if [[ "$package" != streambot-touch ]]; then
    package="$(realpath "$package")"
  fi
  sudo apt-get -y install "$package"
  if [[ "$(dpkg-query -W -f='${Architecture}' streambot-touch)" == all ]]; then
    warn_msg "The configured APT repository supplied the Quickshell package. Set STREAMBOT_TOUCH_DEB to the native .deb for this device."
    exit 1
  fi

  status_msg "Enable seatd service"

  sudo systemctl enable --now seatd

  status_msg "Enable PipeWire Bluetooth audio"

  # PipeWire/WirePlumber run as user services. Linger is enabled later by the
  # installer, but the current user session can already be started/restarted
  # here so newly installed Bluetooth SPA plugins are picked up immediately.
  systemctl --user daemon-reload || true
  systemctl --user enable --now pipewire.socket pipewire-pulse.socket wireplumber.service || true
  systemctl --user restart pipewire.service pipewire-pulse.service wireplumber.service || true

  ok_msg "PipeWire Bluetooth audio support installed"
}


install_matugen() {
  status_msg "Install Matugen"

  if [[ -x "$SCRIPTPATH/install-matugen.sh" ]]; then
    "$SCRIPTPATH/install-matugen.sh"
  else
    warn_msg "install-matugen.sh not found or not executable."
    warn_msg "Continuing with the built-in fallback colors."
  fi
}

cleanup_squeekboard() {
  status_msg "Remove obsolete Squeekboard integration"

  sudo apt-get -y purge squeekboard 2>/dev/null || true

  rm -f "$HOME/.local/bin/streambot-touch-squeekboard"
  rm -rf "$HOME/.local/share/streambot-touch-squeekboard-data"
  rm -rf "$HOME/.local/share/streambot-touch-squeekboard-home"

  ok_msg "Squeekboard removed"
}

modify_user() {
  status_msg "Update user permissions"

  sudo usermod -aG video,render,input,tty "$USER"
  sudo loginctl enable-linger "$USER"
}

install_service() {
  if [[ -x "$SCRIPTPATH/generateService.sh" ]]; then
    "$SCRIPTPATH/generateService.sh" --app_config="$MCCONFIGFILE"
  else
    warn_msg "generateService.sh not found or not executable."
    exit 1
  fi
}

install_labwc_config() {
  if [[ -x "$SCRIPTPATH/installLabwcConfig.sh" ]]; then
    "$SCRIPTPATH/installLabwcConfig.sh" --app_config="$MCCONFIGFILE"
  else
    warn_msg "installLabwcConfig.sh not found or not executable."
    exit 1
  fi
}

install_power_polkit() {
  if [[ -x "$SCRIPTPATH/installPowerPolkit.sh" ]]; then
    "$SCRIPTPATH/installPowerPolkit.sh"
  else
    warn_msg "installPowerPolkit.sh not found or not executable."
    exit 1
  fi
}

install_networkmanager_polkit() {
  if [[ -x "$SCRIPTPATH/installNetworkManagerPolkit.sh" ]]; then
    "$SCRIPTPATH/installNetworkManagerPolkit.sh"
  else
    warn_msg "installNetworkManagerPolkit.sh not found or not executable."
    exit 1
  fi
}

install_wireplumber_bluetooth_config() {
  if [[ -x "$SCRIPTPATH/installWireplumberBluetoothConfig.sh" ]]; then
    "$SCRIPTPATH/installWireplumberBluetoothConfig.sh"
  else
    warn_msg "installWireplumberBluetoothConfig.sh not found or not executable."
    exit 1
  fi
}

check_distribution
questions
setup_apt_dependencies
setup_custom_apt_repo
install_matugen
install_packages
cleanup_squeekboard
modify_user
install_wireplumber_bluetooth_config
install_networkmanager_polkit
install_power_polkit
install_labwc_config
install_service

ok_msg "Installation finished. Reboot is recommended."
