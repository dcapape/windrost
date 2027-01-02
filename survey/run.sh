#!/bin/sh
# Installs and opens the apps given, by their folder in target/survey/apps, or all those that are ready and have no result.
cd "$(dirname "$0")/.." || exit
if [ $# = 0 ]; then
  for folder in target/survey/apps/*/share; do
    name=$(basename "$(dirname "$folder")")
    [ -e "$folder/orders.txt" ] || continue
    grep -q '"nothing x64' "target/survey/apps/$name/route.json" && continue
    [ -e "target/survey/logs/$name/end.txt" ] || set -- "$@" "$name"
  done
fi
SURVEY_MACHINES=${SURVEY_MACHINES:-4} nice cargo xtask survey target/survey "$@"
