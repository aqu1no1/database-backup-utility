#!/usr/bin/env bash
set -euo pipefail

app=$1
data=$(mktemp -d)
if command -v cygpath > /dev/null; then
  DBU_DATA_DIR=$(cygpath -w "$data")
else
  DBU_DATA_DIR=$data
fi
export DBU_DATA_DIR

"$app" &
pid=$!
for _ in {1..20}; do
  sleep 1
  if ! kill -0 "$pid" 2> /dev/null; then
    status=0
    wait "$pid" || status=$?
    echo "O app terminou antes do esperado (código $status)." >&2
    exit 1
  fi
done
kill "$pid"
wait "$pid" || true
test -s "$data/history.sqlite3"
echo "O app abriu, leu o histórico e continuou aberto."
