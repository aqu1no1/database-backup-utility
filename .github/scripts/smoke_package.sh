#!/usr/bin/env bash
set -euo pipefail

archive=$(realpath "$1")
version=${2#v}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export DBU_DATA_DIR="$work/data"

mkdir "$work/package"
case "$archive" in
  *.zip) 7z x "$(cygpath -w "$archive")" "-o$(cygpath -w "$work/package")" > /dev/null ;;
  *) tar -C "$work/package" -xzf "$archive" ;;
esac
cd "$work"

for file in LICENSE-MIT LICENSE-APACHE THIRD-PARTY-LICENSES.md README.md; do
  test -s "package/$file"
done
package/dbu --version | grep -qwF "$version"
if [[ "$archive" != *.zip ]]; then
  test "$(readlink package/database-backup)" = dbu
  package/database-backup --version | grep -qwF "$version"
fi

python3 - <<'PY'
import sqlite3

with sqlite3.connect('origem.db') as db:
    db.execute('CREATE TABLE itens (id INTEGER PRIMARY KEY, nome TEXT NOT NULL)')
    db.executemany('INSERT INTO itens (nome) VALUES (?)', [('um',), ('dois',), ('três',)])
db.close()
PY

package/dbu backup ./origem.db -o ./backups
backup=$(find backups -name '*.sqlite3')
package/dbu verify "$backup"
package/dbu restore "$backup" --to ./copia.db

python3 - <<'PY'
import sqlite3

def rows(path):
    db = sqlite3.connect(path)
    try:
        return db.execute('SELECT id, nome FROM itens ORDER BY id').fetchall()
    finally:
        db.close()

assert len(rows('copia.db')) == 3
assert rows('origem.db') == rows('copia.db')
PY

echo "Pacote $2 conferido: backup, verify e restore em SQLite."
