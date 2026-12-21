#!/usr/bin/env bash
# Ручная проверка в GitHub Actions. Берём исключительно пробы, собранные в этом задании.
set -euo pipefail
test "$GITHUB_ACTIONS" = true
out="$MCSA_PROBES"
launcher="$PWD/tools/jar-launcher"
translator="$PWD/tools/plugin-translator"
export JAVA_HOME="$JAVA_HOME_17_X64"
export MCSA_JDK_BIN="$JAVA_HOME/bin"
export PATH="$MCSA_JDK_BIN:$PATH"
export PYTHONDONTWRITEBYTECODE=1
test -f "$out/jvm/libs/jvm-probe.jar"
test -x "$out/hosting-core"

# Загрузка разрешённых таблиц по зафиксированному размеру и SHA-256.
python3 - "$out" <<'PY'
import json
from pathlib import Path
import sys

sys.path.insert(0, 'tools/protocol-bridge')
from generate_client_chain import locked

folder = Path(sys.argv[1])
p774 = json.loads(Path('tools/protocol-bridge/step1-sources-774.json').read_text())['protocol']
sources = json.loads(Path('tools/blackbox/ci/sources-777.json').read_text())['json_files']
p777 = next(v for v in sources if v['file'] == 'protocol.json')
locked(folder, '774.json', p774, fetch=True)
locked(folder, '777.json', p777, fetch=True)
PY
schemas=(--schema774 "$out/774.json" --schema777 "$out/777.json")
probe=(--bundled --launcher "$launcher/dist/server.jar" --java "$JAVA_HOME/bin/java"
       --probe "$out/jvm/libs/jvm-probe.jar" --jars "$out/build/jars")

check_plugins() {
    python3 "$launcher/check_plugins.py" "${probe[@]}" "${schemas[@]}" "$@"
}

# При входе и после op/deop клиент получает уровень прав своей сущности.
python3 tools/protocol-bridge/probe_op_levels.py --binary "$out/hosting-core" --port 27146 "${schemas[@]}"

# Тестируем даже при отсутствии Java в PATH дочернего процесса ядра.
check_plugins --binary "$out/hosting-core" --first 774 --modes mixed \
  --output "$out/hosting-glibc" --port 27001
python3 "$translator/build-fixtures.py"
root="$PWD"
mkdir -p tmp/java-test
for fixture in command bossbar; do
    (cd tmp/java-test && java -jar "$launcher/dist/server.jar" --prepare-bukkit "$translator/target/$fixture.jar" "$root")
done
python3 "$launcher/check_prepared.py" --binary "$out/hosting-core" --port 27002 \
  --prepared tmp/java-test/plugins/java-command "${schemas[@]}" --output "$out/hosting-prepared"
python3 "$translator/bossbar_ci.py" runtime --output "$out/hosting-bossbar" || {
    tail -n 40 "$out/hosting-bossbar"/runtime-*.log
    exit 1
}

# Сервер на хостинге может использовать другую версию glibc.
CC_x86_64_unknown_linux_musl=musl-gcc cargo build --release --locked \
  --target x86_64-unknown-linux-musl --bin mcsheriffanya
binary="$PWD/target/x86_64-unknown-linux-musl/release/mcsheriffanya"
MCSA_BUNDLE_CORE="$binary" bash "$launcher/build.sh"
check_plugins --binary "$binary" --first 777 --output "$out/hosting-musl" --port 27005
dest="$RUNNER_TEMP/hosting-linux-x64"
mkdir "$dest"
cp "$launcher/dist/server.jar" "$binary" "$dest/"
git rev-parse HEAD > "$dest/commit.txt"
(cd "$dest" && sha256sum server.jar mcsheriffanya commit.txt | tee SHA256SUMS)
