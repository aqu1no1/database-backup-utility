#!/usr/bin/env bash
set -euo pipefail

package=$1
work=$(mktemp -d)
target="$work/app"
MSYS2_ARG_CONV_EXCL='*' "$package" /S "/D=$(cygpath -w "$target")"
for file in LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.md THIRD-PARTY-LICENSES-WEB.txt; do
  test -s "$target/licenses/$file"
done
"$(dirname "$0")/smoke_app.sh" "$target/database-backup-desktop.exe"
MSYS2_ARG_CONV_EXCL='*' "$target/uninstall.exe" /S
for _ in {1..30}; do
  [[ -e "$target/database-backup-desktop.exe" ]] || break
  sleep 1
done
test ! -e "$target/database-backup-desktop.exe"
echo "Pacote $2 conferido: instala, abre, lê o histórico e desinstala."
