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

for file in LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.md THIRD-PARTY-LICENSES-WEB.txt; do
  test -s "$docs/$file"
done

status=0
xvfb-run -a dbus-run-session -- timeout 20 /usr/bin/database-backup-desktop || status=$?
if [[ "$status" -ne 124 ]]; then
  echo "O app instalado terminou antes do esperado (código $status)." >&2
  exit 1
fi
test -s "$DBU_DATA_DIR/history.sqlite3"

sudo apt-get remove -y database-backup-utility
test ! -e /usr/bin/database-backup-desktop
echo "Pacote $2 conferido: instala, abre, lê o histórico e desinstala."
