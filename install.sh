#!/usr/bin/env bash
# Installs or updates the ShackStack station service on the Linux computer at the radio.
# Run it again at any time to update. See ./install.sh --help and docs/remote.md.
#
# Everything is inside functions so that bash has read the whole file before it runs any of it:
# updating the checkout can replace this file while it is running.
set -Eeuo pipefail

REPO_URL=https://github.com/na4wx/ShackStack.git
SERVICE=shackstack-stationd
UNIT=/etc/systemd/system/$SERVICE.service
LAUNCHER=/usr/local/bin/shackstack-stationd-run
PORT=14747
RUST_MIN=1.97
NODE_MAJOR=24
PRIVATE_NODE=${XDG_DATA_HOME:-$HOME/.local/share}/shackstack/node

usage() {
  cat <<'HELP'
Installs or updates the ShackStack station service (Debian, Ubuntu, Fedora, Arch and relatives).

  ./install.sh [options]

With no options: a first run asks how to set the service up; a later run updates it to the newest
version and keeps its settings, access tokens, logbook and transmit choice.

Setup (each keeps its current value when left out)
  --lan               let other computers on your network connect
  --local             only this computer may connect (use an SSH tunnel from others)
  --interface NAME    network interface to use with --lan (default: the one with the default route)
  --transmit          allow the radio to be keyed through this service
  --no-transmit       receive only (the default for a new install)
  --token NAME        create an administrator access token with this name

Running
  --dir PATH          where the ShackStack checkout is or goes (default: this one, or ~/ShackStack)
  --no-update         build the checkout as it is, without fetching the newest version
  --jobs N            compile N files at once (default: chosen from memory and processors)
  -y, --yes           ask nothing; also confirms that the radio is not transmitting
  --uninstall         remove the service; keeps the checkout, logbook and tokens
  -h, --help          show this help

Run it as your normal user, not with sudo: it asks for your password when it needs it.
HELP
}

say() { printf '\n\033[1m==> %s\033[0m\n' "$*"; }
note() { printf '    %s\n' "$*"; }
warn() { printf '\033[33mWarning:\033[0m %s\n' "$*" >&2; }
die() { printf '\033[31mError:\033[0m %s\n' "$*" >&2; exit 1; }

have() { command -v "$1" >/dev/null 2>&1; }

# The terminal, even when this script itself arrives on standard input (curl | bash).
can_ask() { [ "$YES" = 0 ] && { : </dev/tty; } 2>/dev/null; }

# ask QUESTION DEFAULT(y|n)
ask() {
  local reply hint='[y/N]'
  [ "$2" = y ] && hint='[Y/n]'
  read -r -p "$1 $hint " reply </dev/tty || reply=
  case "${reply:-$2}" in [Yy]*) return 0 ;; *) return 1 ;; esac
}

# version_at_least HAVE WANT
version_at_least() { [ "$(printf '%s\n%s\n' "$2" "$1" | sort -V | head -n1)" = "$2" ]; }

parse_args() {
  ARGS=("$@")
  YES=0 UPDATE=1 UNINSTALL=0 DIR='' JOBS=''
  LISTEN='' IFACE='' TRANSMIT='' TOKEN='' UPDATED=${SHACKSTACK_INSTALL_UPDATED:-0}
  while [ $# -gt 0 ]; do
    case "$1" in
      --dir | --interface | --token | --jobs) [ $# -ge 2 ] && [ -n "$2" ] || die "$1 needs a value." ;;
    esac
    case "$1" in
      --lan) LISTEN=lan ;;
      --local) LISTEN=local ;;
      --interface) IFACE=$2 LISTEN=${LISTEN:-lan}; shift ;;
      --transmit) TRANSMIT=yes ;;
      --no-transmit) TRANSMIT=no ;;
      --token) TOKEN=$2; shift ;;
      --dir) DIR=$2; shift ;;
      --jobs) JOBS=$2; shift ;;
      --no-update) UPDATE=0 ;;
      -y | --yes) YES=1 ;;
      --uninstall) UNINSTALL=1 ;;
      -h | --help) usage; exit 0 ;;
      *) die "Unknown option: $1 (see --help)" ;;
    esac
    shift
  done
  [[ -z "$JOBS" || "$JOBS" =~ ^[1-9][0-9]*$ ]] || die "--jobs needs a whole number."
  [[ -z "$TOKEN" || "$TOKEN" =~ ^[A-Za-z0-9._-]+$ ]] || die "A token name may use letters, digits, dot, dash and underscore."
  [[ -z "$IFACE" || "$IFACE" =~ ^[A-Za-z0-9._:@-]+$ ]] || die "$IFACE is not an interface name."
}

check_system() {
  [ "$(uname -s)" = Linux ] || die "This installs the station service on Linux. On a Mac or Windows PC, use the desktop app."
  [ "$(id -u)" != 0 ] || die "Run this as your normal user, without sudo. The service runs as you, not as root."
  [ -d /run/systemd/system ] || die "This computer does not use systemd, which starts the service at boot."
  have sudo || die "sudo is needed to install packages and the service."
  case "$(uname -m)" in
    x86_64 | aarch64) ;;
    *) die "A 64-bit Intel/AMD or ARM system is needed; this is $(uname -m)." ;;
  esac
}

is_checkout() { [ -f "$1/Cargo.toml" ] && [ -d "$1/apps/stationd" ]; }

choose_dir() {
  local here=''
  if [ -n "${BASH_SOURCE[0]:-}" ] && [ -f "${BASH_SOURCE[0]}" ]; then
    here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)
  fi
  if [ -z "$DIR" ]; then
    if [ -n "$here" ] && is_checkout "$here"; then DIR=$here; else DIR=$HOME/ShackStack; fi
  fi
  case "$DIR" in /*) ;; *) DIR=$PWD/$DIR ;; esac
  if [ -d "$DIR" ]; then DIR=$(cd "$DIR" && pwd -P); fi
  # The path goes into the systemd unit.
  [[ "$DIR" =~ ^[A-Za-z0-9/._+@-]+$ ]] || die "Use a folder without spaces or special characters: $DIR"
}

unit_env() { # NAME: its value in the installed unit
  systemctl show "$SERVICE" -p Environment --value 2>/dev/null | tr ' ' '\n' | tr -d '"' | sed -n "s/^$1=//p" | tail -n1
}

# What is installed now, so that an update changes nothing the operator chose.
read_existing() {
  EXISTS=0 DATA='' FIXTURES='' EXTRA_ARGS='' OLD_LISTEN='' OLD_IFACE='' OLD_TRANSMIT=no
  systemctl cat "$SERVICE" >/dev/null 2>&1 || return 0
  EXISTS=1
  local exec_start user dir args word
  exec_start=$(systemctl show "$SERVICE" -p ExecStart --value)
  user=$(systemctl show "$SERVICE" -p User --value)
  [ "${user:-root}" = "$(id -un)" ] || die "The installed service runs as '${user:-root}', but you are '$(id -un)'. Run this as that user."
  case "$exec_start" in
    *"path=$LAUNCHER "*)
      dir=$(unit_env SHACKSTACK_DIR)
      dir=$(readlink -f "${dir:-$HOME/ShackStack}")
      ;;
    *) die "The installed $SERVICE service was set up another way, so this script will not change it.
Remove $UNIT (sudo systemctl disable --now $SERVICE first), then run this again." ;;
  esac
  [ "$dir" = "$DIR" ] || die "The installed service runs from $dir, not $DIR.
Run: $dir/install.sh   (or add --dir $dir)"
  DATA=$(unit_env SHACKSTACK_DATA_DIR)
  FIXTURES=$(unit_env SHACKSTACK_FIXTURES)
  OLD_LISTEN=$(unit_env SHACKSTACK_LISTEN)
  OLD_LISTEN=${OLD_LISTEN:-lan}
  OLD_IFACE=$(unit_env SHACKSTACK_IFACE)
  # Earlier launchers had the interface written into them.
  [ -n "$OLD_IFACE" ] || OLD_IFACE=$(sed -n 's/^IFACE=\([A-Za-z0-9._:@-]*\)$/\1/p' "$LAUNCHER" 2>/dev/null | head -n1)
  # The value may hold several flags, which systemctl prints inside one pair of quotes.
  args=$(systemctl cat "$SERVICE" | sed -n 's/^Environment="\{0,1\}SHACKSTACK_STATIOND_ARGS=\([^"]*\)"\{0,1\}$/\1/p' | tail -n1)
  for word in $args; do
    if [ "$word" = --allow-radio-transmit ]; then OLD_TRANSMIT=yes; else EXTRA_ARGS="$EXTRA_ARGS $word"; fi
  done
}

choose_settings() {
  if [ "$EXISTS" = 1 ]; then
    if [ -z "$IFACE" ]; then IFACE=$OLD_IFACE; fi
    LISTEN=${LISTEN:-$OLD_LISTEN} TRANSMIT=${TRANSMIT:-$OLD_TRANSMIT}
  else
    if [ -z "$LISTEN" ]; then
      LISTEN=local
      if can_ask; then
        echo
        echo "The connection is not encrypted. Anyone on your network who captures an access token can use the station."
        if ask "Let other computers on your network connect to this station?" y; then LISTEN=lan; fi
      fi
    fi
    if [ -z "$TRANSMIT" ]; then
      TRANSMIT=no
      if can_ask; then
        echo
        echo "Transmitting lets anyone with an administrator token key your radio, under your station's licence."
        if ask "Allow the radio to transmit through this service?" n; then TRANSMIT=yes; fi
      fi
    fi
  fi
  if [ "$LISTEN" = lan ] && [ -n "$IFACE" ]; then
    ip link show dev "$IFACE" >/dev/null 2>&1 || die "There is no network interface named $IFACE. 'ip -br addr' lists them."
  fi
}

show_plan() {
  say "ShackStack station service: $([ "$EXISTS" = 1 ] && echo update || echo new install)"
  note "Folder:    $DIR"
  note "Reachable: $([ "$LISTEN" = lan ] && echo "from your network, port $PORT${IFACE:+, on $IFACE}" || echo "from this computer only, port $PORT")"
  note "Transmit:  $([ "$TRANSMIT" = yes ] && echo ALLOWED || echo "off (receive only)")"
}

install_packages() {
  say "Installing build tools"
  if have apt-get; then
    local want=(git curl ca-certificates xz-utils build-essential gfortran pkg-config libasound2-dev iproute2) missing=() p
    for p in "${want[@]}"; do
      dpkg-query -W -f='${Status}' "$p" 2>/dev/null | grep -q 'ok installed' || missing+=("$p")
    done
    if [ ${#missing[@]} -gt 0 ]; then
      sudo apt-get update
      sudo DEBIAN_FRONTEND=noninteractive apt-get install -y "${missing[@]}"
    fi
  elif have dnf; then
    sudo dnf install -y git curl ca-certificates tar xz gcc gcc-c++ gcc-gfortran make pkgconf-pkg-config alsa-lib-devel iproute
  elif have pacman; then
    # No -y here: refreshing the package list without a full upgrade can break an Arch system.
    sudo pacman -S --needed --noconfirm git curl ca-certificates tar xz base-devel gcc-fortran alsa-lib iproute2 ||
      die "pacman could not install the packages. Run 'sudo pacman -Syu', then this again."
  else
    die "No apt, dnf or pacman here. Install git, curl, xz, C, C++ and Fortran compilers, pkg-config and the ALSA headers by hand."
  fi
  note "Ready"
}

install_rust() {
  say "Checking Rust"
  # shellcheck disable=SC1091
  if [ -f "$HOME/.cargo/env" ]; then . "$HOME/.cargo/env"; fi
  local current
  current=$(cd "$HOME" && rustc --version 2>/dev/null | awk '{print $2}') || true
  if [ -z "$current" ] || ! version_at_least "$current" "$RUST_MIN" || ! have cargo; then
    if have rustup; then
      rustup toolchain install stable --profile minimal
      rustup default stable
    else
      # Rust's own installer, into ~/.cargo and ~/.rustup.
      curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs -o "$WORK/rustup-init.sh"
      sh "$WORK/rustup-init.sh" -y --profile minimal --default-toolchain stable
      # shellcheck disable=SC1091
      . "$HOME/.cargo/env"
    fi
    current=$(rustc --version | awk '{print $2}')
    version_at_least "$current" "$RUST_MIN" || die "Rust $RUST_MIN or newer is needed; found $current at $(command -v rustc)."
  fi
  note "Rust $current"
}

node_ok() {
  have node && have corepack && [ "$(node -p 'process.versions.node.split(".")[0]' 2>/dev/null || echo 0)" -ge "$NODE_MAJOR" ]
}

install_node() {
  say "Checking Node"
  if ! node_ok; then PATH=$PRIVATE_NODE/bin:$PATH; fi
  if ! node_ok; then
    # A private copy, so the system's own Node is left alone.
    local base=https://nodejs.org/dist/latest-v$NODE_MAJOR.x arch file
    case "$(uname -m)" in x86_64) arch=x64 ;; *) arch=arm64 ;; esac
    curl -fsSL "$base/SHASUMS256.txt" -o "$WORK/SHASUMS256.txt"
    file=$(awk '{print $2}' "$WORK/SHASUMS256.txt" | grep -E "^node-v[0-9.]+-linux-$arch\.tar\.xz$" | head -n1)
    [ -n "$file" ] || die "Could not find Node $NODE_MAJOR for this computer at $base."
    curl -fsSL "$base/$file" -o "$WORK/$file"
    (cd "$WORK" && grep " $file\$" SHASUMS256.txt | sha256sum -c --quiet -) || die "The Node download is damaged. Try again."
    rm -rf "$PRIVATE_NODE"
    mkdir -p "$PRIVATE_NODE"
    tar -xJf "$WORK/$file" -C "$PRIVATE_NODE" --strip-components=1
    hash -r
    node_ok || die "Node $NODE_MAJOR was installed in $PRIVATE_NODE but does not run."
  fi
  note "Node $(node --version)"
}

get_source() {
  if [ ! -e "$DIR" ]; then
    say "Downloading ShackStack"
    git clone "$REPO_URL" "$DIR"
    DIR=$(cd "$DIR" && pwd -P)
    return
  fi
  is_checkout "$DIR" || die "$DIR exists but is not a ShackStack checkout. Choose another folder with --dir."
  if [ "$UPDATE" = 0 ] || [ "$UPDATED" = 1 ]; then return 0; fi
  say "Getting the newest version"
  [ -d "$DIR/.git" ] || die "$DIR is not a git checkout, so it cannot be updated. Add --no-update to build it as it is."
  local branch before
  branch=$(git -C "$DIR" symbolic-ref --quiet --short HEAD || echo 'no branch')
  [ "$branch" = main ] || die "$DIR is on '$branch', not main. Run 'git -C $DIR switch main', or add --no-update to build what is there."
  if [ -n "$(git -C "$DIR" status --porcelain --untracked-files=no)" ]; then
    git -C "$DIR" status --short --untracked-files=no >&2
    die "The files above were changed on this computer. Commit or undo them, or add --no-update to build them as they are."
  fi
  before=$(git -C "$DIR" rev-parse HEAD)
  git -C "$DIR" pull --ff-only || die "Could not update $DIR. If it has commits of its own, push or remove them; nothing was changed."
  if [ "$before" != "$(git -C "$DIR" rev-parse HEAD)" ] && [ -f "$DIR/install.sh" ]; then
    note "Continuing with the new version's installer"
    rm -rf "$WORK"
    SHACKSTACK_INSTALL_UPDATED=1 exec bash "$DIR/install.sh" ${ARGS[@]+"${ARGS[@]}"} --dir "$DIR" \
      "--$LISTEN" "$([ "$TRANSMIT" = yes ] && echo --transmit || echo --no-transmit)"
  fi
}

pick_jobs() {
  local cores mem free
  cores=$(nproc)
  mem=$(awk '/^MemTotal/ {print int($2 / 1048576 + 0.5)}' /proc/meminfo)
  if [ -z "$JOBS" ]; then
    JOBS=$((mem / 2))
    if [ "$JOBS" -lt 1 ]; then JOBS=1; fi
    if [ "$JOBS" -gt "$cores" ]; then JOBS=$cores; fi
  fi
  free=$(df -Pk "$DIR" | awk 'NR==2 {print int($4 / 1048576)}')
  if [ "$free" -lt 3 ] && [ ! -x "$BINARY" ]; then warn "only $free GB free on this disk; a first build needs about 3 GB."; fi
}

# Keeps the working program and web page until the new ones are known to run.
keep_previous() {
  rm -rf "$KEEP"
  mkdir -p "$KEEP"
  if [ -x "$BINARY" ]; then cp -p "$BINARY" "$KEEP/program"; fi
  if [ -f "$WEB/index.html" ]; then cp -Rp "$WEB" "$KEEP/web"; fi
  RESTORE=1
}

put_back() {
  RESTORE=0
  # Removed first: cargo's own copy shares the same file.
  if [ -f "$KEEP/program" ]; then rm -f "$BINARY" && cp -p "$KEEP/program" "$BINARY"; fi
  if [ -d "$KEEP/web" ]; then rm -rf "$WEB" && cp -Rp "$KEEP/web" "$WEB"; fi
  if [ -f "$KEEP/unit" ]; then
    sudo install -m 644 "$KEEP/unit" "$UNIT" && sudo install -m 755 "$KEEP/launcher" "$LAUNCHER" && sudo systemctl daemon-reload
  elif [ "$INSTALLED" = 1 ]; then
    # A first install that does not run: do not leave it failing at every boot.
    sudo systemctl disable --now "$SERVICE" 2>/dev/null
  fi
}

build() {
  cd "$DIR"
  unset CARGO_TARGET_DIR CARGO_BUILD_TARGET
  keep_previous
  say "Building the station service, $JOBS at a time (the first build is slow)"
  cargo build --release --locked -p shackstack-stationd -j "$JOBS"
  say "Building the web page"
  export COREPACK_ENABLE_DOWNLOAD_PROMPT=0
  corepack pnpm install --frozen-lockfile
  corepack pnpm --filter ./apps/desktop build
}

station_program() {
  env ${DATA:+"SHACKSTACK_DATA_DIR=$DATA"} "$BINARY" "$@"
}

check_token_name() {
  local file=${DATA:-$DIR/.shackstack-data}/tokens.json
  if [ -n "$TOKEN" ] && grep -qs "\"name\": *\"$TOKEN\"" "$file"; then
    die "There is already a token named $TOKEN. Choose another name, or remove it from $file first."
  fi
}

make_token() {
  local file=${DATA:-$DIR/.shackstack-data}/tokens.json have_tokens=0
  if [ -f "$file" ] && grep -q '"sha256"' "$file"; then have_tokens=1; fi
  if [ -z "$TOKEN" ]; then
    # Both are refused without a token, and a page on this computer alone needs none.
    if [ "$have_tokens" = 1 ] || { [ "$LISTEN" = local ] && [ "$TRANSMIT" = no ]; }; then return 0; fi
    TOKEN=desktop
  fi
  say "Creating the administrator token '$TOKEN'"
  TOKEN_TEXT=$(station_program add-token "$TOKEN" admin)
  chmod 600 "$file"
  note "It is shown at the end."
}

write_unit() {
  local groups='' g args="$EXTRA_ARGS"
  # Sound cards and serial ports: Debian and Fedora call the second group dialout, Arch uucp.
  if getent group audio >/dev/null; then groups=audio; fi
  for g in dialout uucp; do
    if getent group "$g" >/dev/null; then groups="$groups $g"; break; fi
  done
  if [ "$TRANSMIT" = yes ]; then args="$args --allow-radio-transmit"; fi
  {
    echo "# Written by ShackStack's install.sh. Change it with that script's options."
    echo "[Unit]"
    echo "Description=ShackStack station service"
    echo "After=network-online.target sound.target"
    echo "Wants=network-online.target"
    echo
    echo "[Service]"
    echo "User=$(id -un)"
    echo "Group=$(id -gn)"
    echo "SupplementaryGroups=${groups# }"
    echo "Environment=SHACKSTACK_DIR=$DIR"
    echo "Environment=SHACKSTACK_LISTEN=$LISTEN"
    if [ -n "$IFACE" ]; then echo "Environment=SHACKSTACK_IFACE=$IFACE"; fi
    if [ -n "$DATA" ]; then echo "Environment=SHACKSTACK_DATA_DIR=$DATA"; fi
    if [ -n "$FIXTURES" ]; then echo "Environment=SHACKSTACK_FIXTURES=$FIXTURES"; fi
    if [ -n "$args" ]; then echo "Environment=\"SHACKSTACK_STATIOND_ARGS=${args# }\""; fi
    echo "ExecStart=$LAUNCHER"
    echo "Restart=on-failure"
    echo "RestartSec=5"
    echo
    echo "[Install]"
    echo "WantedBy=multi-user.target"
  } >"$WORK/unit"
}

# Contacts and settings, copied while nothing is writing to them. The last three are kept.
back_up_data() {
  local data=${DATA:-$DIR/.shackstack-data} to
  [ -d "$data" ] || return 0
  to=$data/backups/$(date +%Y%m%d-%H%M%S)
  mkdir -p "$to"
  find "$data" -maxdepth 1 -type f \( -name '*.sqlite*' -o -name '*.json' \) -exec cp -p {} "$to/" \;
  if ! rmdir "$to" 2>/dev/null; then note "Logbook and settings backed up in $to"; fi
  find "$data/backups" -mindepth 1 -maxdepth 1 -type d -name '20*-*' | sort -r | tail -n +4 |
    while IFS= read -r old; do rm -rf "$old"; done
}

# Waits until the program just built answers, not one left over from before.
healthy() {
  local pid address
  for _ in $(seq 1 75); do
    pid=$(systemctl show "$SERVICE" -p MainPID --value)
    if [ "${pid:-0}" != 0 ] && [ "$(sudo readlink "/proc/$pid/exe" 2>/dev/null)" = "$BINARY" ]; then
      address=$(sudo ss -ltnpH "sport = :$PORT" 2>/dev/null | grep "pid=$pid," | awk '{print $4}' | head -n1)
      if [ -n "$address" ] && [ "$(curl -fsS --noproxy '*' -m 3 "http://$address/api/health" 2>/dev/null)" = ok ]; then
        ADDRESS=$address
        return 0
      fi
    fi
    sleep 1
  done
  return 1
}

start_service() {
  local running=0
  if systemctl is-active --quiet "$SERVICE"; then running=1; fi
  if [ "$running" = 1 ] && [ "$YES" = 0 ]; then
    can_ask || die "The service is running. Add --yes to restart it, once the radio is not transmitting."
    echo
    ask "Restart the station now? Say yes only when the radio is NOT transmitting." n ||
      die "Not restarted. The version that was running is still in place; run this again when you are ready."
  fi
  say "Starting the service"
  if [ -f "$UNIT" ] && [ -f "$LAUNCHER" ]; then
    sudo cat "$UNIT" >"$KEEP/unit"
    sudo cat "$LAUNCHER" >"$KEEP/launcher"
    if ! grep -q "install.sh" "$UNIT"; then
      sudo cp -p "$UNIT" "$UNIT.before-install-sh"
      note "Your own service file is kept as $UNIT.before-install-sh"
    fi
  fi
  if [ "$running" = 1 ]; then sudo systemctl stop "$SERVICE"; STOPPED=1; fi
  back_up_data
  INSTALLED=1
  sudo install -m 755 "$DIR/deploy/systemd/shackstack-stationd-run" "$LAUNCHER"
  sudo install -m 644 "$WORK/unit" "$UNIT"
  sudo systemctl daemon-reload
  sudo systemctl enable "$SERVICE" 2>/dev/null
  sudo systemctl restart "$SERVICE"
  if healthy; then
    RESTORE=0 STOPPED=0
    rm -rf "$KEEP"
    return
  fi
  sudo journalctl -u "$SERVICE" -n 30 --no-pager >&2 || true
  die "The new version did not start; its messages are above."
}

finish() {
  local version
  version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$DIR/Cargo.toml" | head -n1)
  say "ShackStack $version is running and will start with the computer"
  note "Address:  $ADDRESS   (web page: http://$ADDRESS)"
  note "Transmit: $([ "$TRANSMIT" = yes ] && echo ALLOWED || echo "off (receive only)")"
  if [ "$LISTEN" = lan ]; then
    note "In the desktop app: Settings > Station > Station location > Run another computer's station."
    if have ufw && sudo ufw status 2>/dev/null | grep -q '^Status: active'; then
      note "The ufw firewall is on. If others cannot connect: sudo ufw allow $PORT/tcp"
    elif have firewall-cmd && sudo firewall-cmd --state >/dev/null 2>&1; then
      note "firewalld is on. If others cannot connect: sudo firewall-cmd --permanent --add-port=$PORT/tcp && sudo firewall-cmd --reload"
    fi
  else
    note "From another computer: ssh -L $PORT:127.0.0.1:$PORT $(id -un)@$(uname -n)"
  fi
  if [ -n "$TOKEN_TEXT" ]; then
    echo
    echo "$TOKEN_TEXT"
    echo "Copy it now: it cannot be shown again."
  fi
  echo
  echo "Connect the radio and choose its audio in the app: the service forgets both when it restarts."
}

uninstall() {
  if [ ! -f "$UNIT" ] && [ ! -f "$LAUNCHER" ]; then
    echo "The service is not installed."
    return
  fi
  if [ "$YES" = 0 ]; then
    can_ask || die "Add --yes to remove the service without being asked."
    ask "Stop and remove the station service? Say yes only when the radio is NOT transmitting." n || die "Nothing was removed."
  fi
  sudo systemctl disable --now "$SERVICE" 2>/dev/null || true
  sudo rm -f "$UNIT" "$LAUNCHER"
  sudo systemctl daemon-reload
  sudo systemctl reset-failed "$SERVICE" 2>/dev/null || true
  say "The service is removed"
  note "The checkout, with the logbook and tokens in .shackstack-data, was left alone."
}

clean_up() {
  local status=$?
  trap - EXIT
  set +e
  if [ "$status" != 0 ] && [ "$RESTORE" = 1 ]; then
    put_back
    if [ "$STOPPED" = 1 ]; then
      if sudo systemctl restart "$SERVICE"; then
        echo "The previous version was put back and started." >&2
      else
        echo "The previous version was put back but did not start. See: journalctl -u $SERVICE -n 50" >&2
      fi
    fi
  fi
  if [ "$status" != 0 ] && [ -n "$TOKEN_TEXT" ]; then printf '\nThis token was created and works at the next start:\n%s\n' "$TOKEN_TEXT"; fi
  rm -rf "$WORK"
  exit "$status"
}

main() {
  RESTORE=0 STOPPED=0 INSTALLED=0 TOKEN_TEXT='' ADDRESS=''
  parse_args "$@"
  check_system
  WORK=$(mktemp -d)
  trap clean_up EXIT
  trap 'exit 130' INT TERM HUP
  if [ "$UNINSTALL" = 1 ]; then
    uninstall
    exit 0
  fi
  choose_dir
  read_existing
  check_token_name
  choose_settings
  if [ "$UPDATED" = 0 ]; then
    show_plan
    if can_ask; then ask "Go ahead?" y || die "Nothing was changed."; fi
  fi
  install_packages
  get_source
  BINARY=$DIR/target/release/shackstack-stationd
  WEB=$DIR/apps/desktop/dist
  KEEP=$DIR/target/install-previous
  install_rust
  install_node
  pick_jobs
  build
  make_token
  write_unit
  start_service
  finish
  exit 0
}

main "$@"
