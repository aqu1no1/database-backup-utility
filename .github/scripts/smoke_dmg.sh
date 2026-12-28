#!/usr/bin/env bash
set -euo pipefail

package=$1
version=${2#v}
mount=$(mktemp -d)
work=$(mktemp -d)
hdiutil attach "$package" -nobrowse -readonly -mountpoint "$mount"
trap 'hdiutil detach "$mount" -force > /dev/null || true' EXIT

cp -R "$mount/Database Backup Utility.app" "$work/"
app="$work/Database Backup Utility.app"
codesign --verify --deep --strict "$app"
test "$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")" = "$version"
for file in LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.md THIRD-PARTY-LICENSES-WEB.txt; do
  test -s "$app/Contents/Resources/licenses/$file"
done
"$(dirname "$0")/smoke_app.sh" "$app/Contents/MacOS/database-backup-desktop"
echo "Pacote $2 conferido: assinatura local íntegra, abre e lê o histórico."
