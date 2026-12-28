#!/usr/bin/env bash
set -euo pipefail

package=$(realpath "$1")
version=${2#v}
docs=/usr/share/doc/database-backup-utility
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export DBU_DATA_DIR="$work/data"

test "$(dpkg-deb -f "$package" Package)" = database-backup-utility
test "$(dpkg-deb -f "$package" Version)" = "$version"
sudo apt-get install -y "$package"

for file in LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.md THIRD-PARTY-LICENSES-CLI.md THIRD-PARTY-LICENSES-WEB.txt; do
  test -s "$docs/$file"
done

/usr/bin/dbu --version | grep -qwF "$version"

status=0
xvfb-run -a dbus-run-session -- timeout 20 /usr/bin/database-backup-desktop || status=$?
if [[ "$status" -ne 124 ]]; then
  echo "O app instalado terminou antes do esperado (código $status)." >&2
  exit 1
fi
test -s "$DBU_DATA_DIR/history.sqlite3"

sudo loginctl enable-linger "$(id -un)"
XDG_RUNTIME_DIR="/run/user/$(id -u)"
export XDG_RUNTIME_DIR
export DBUS_SESSION_BUS_ADDRESS="unix:path=$XDG_RUNTIME_DIR/bus"
for _ in {1..30}; do
  [[ -S "$XDG_RUNTIME_DIR/bus" ]] && break
  sleep 1
done
unit=database-backup-utility
/usr/bin/dbu schedule install
systemctl --user is-active "$unit.timer"
systemctl --user start "$unit.service"
test "$(systemctl --user show -P Result "$unit.service")" = success
systemctl --user show -P ExecStart "$unit.service" | grep -qF /usr/bin/dbu
/usr/bin/dbu schedule uninstall
test ! -e "${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/$unit.timer"

sudo apt-get remove -y database-backup-utility
test ! -e /usr/bin/database-backup-desktop
test ! -e /usr/bin/dbu
echo "Pacote $2 conferido: instala, abre, lê o histórico, executa o timer e desinstala."
