#!/usr/bin/env bash
# `kiln migrate scan` against the runner's own Docker and Podman (ADR 0108): what they really print.
# Nothing is pulled: each image is one small program that waits, under a database's name.
set -euo pipefail
kiln=$1
dir=$(mktemp -d)
echo 'extern int pause(void); int main(void) { return pause(); }' > "$dir/w.c"
gcc -static -o "$dir/w" "$dir/w.c"
home=$(mktemp -d)
status=0
for engine in docker podman; do
  command -v "$engine" > /dev/null || { echo "::error::no $engine on this runner"; exit 1; }
  tar -C "$dir" -c w | "$engine" import - localhost/kiln/mysql:8.4 > /dev/null
  "$engine" tag localhost/kiln/mysql:8.4 localhost/kiln/postgres:17
  "$engine" run -d --name "kiln-$engine-shop" -p 13307:3306 localhost/kiln/mysql:8.4 /w > /dev/null
  "$engine" run -d --name "kiln-$engine-hidden" localhost/kiln/postgres:17 /w > /dev/null
  "$engine" create --name "kiln-$engine-old" -p 15433:5432 localhost/kiln/postgres:17 /w > /dev/null
  "$engine" ps --all
  # A state of its own, so that nothing of the runner's is read or written.
  answer=$(XDG_CONFIG_HOME="$home/c" XDG_DATA_HOME="$home/d" XDG_STATE_HOME="$home/s" "$kiln" --json migrate scan | tail -1)
  expect() {
    jq -e --arg e "$engine" "$1" <<< "$answer" > /dev/null || { echo "::error::$engine: $2"; status=1; }
  }
  expect '.data.containers | map(select(.name == "kiln-\($e)-shop")) | .[0] | .running and .port == 13307 and .kind == "mysql"' 'the published one'
  expect '.data.containers | map(select(.name == "kiln-\($e)-hidden")) | .[0] | .running and .port == null and .kind == "postgres"' 'the one without a port'
  expect '.data.containers | map(select(.name == "kiln-\($e)-old")) | .[0] | .running == false' 'the stopped one'
  expect '.data.servers | map(select(.port == 13307)) | .[0].program | contains("kiln-\($e)-shop")' 'its name among the servers'
  [ "$status" = 0 ] || jq . <<< "$answer"
  "$engine" rm -f "kiln-$engine-shop" "kiln-$engine-hidden" "kiln-$engine-old" > /dev/null
done
exit "$status"
