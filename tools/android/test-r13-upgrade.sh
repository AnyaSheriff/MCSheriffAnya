#!/usr/bin/env bash
# Только для отдельного задания CI: после fetch-runtime.py вызвать build,
# затем device в новом эмуляторе. Публиковать только android-files-evidence/.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ ${GITHUB_ACTIONS:-} == true && ${TEST_API:-} =~ ^(24|36)$ ]]
source_commit=ea516b206ce362ac9bf22da8fdf6543a24dc7c36
export CANDIDATE=https://raw.githubusercontent.com/AnyaSheriff/MCSheriffAnya/android-updates/candidate-r13.json
fixture="${RUNNER_TEMP:?}/mcsa-r13-fixture"
evidence="$PWD/android-files-evidence"
case ${1:-} in
  build)
    mkdir "$fixture" "$evidence"
    # В неглубоком checkout нужен только тег исходного приложения.
    if ! git cat-file -e "$source_commit^{commit}" 2>/dev/null; then
      git fetch --no-tags --depth=1 https://github.com/AnyaSheriff/MCSheriffAnya.git refs/tags/android-0.2.5-preview
      [[ $(git rev-parse 'FETCH_HEAD^{commit}') == "$source_commit" ]]
    fi
    git archive "$source_commit" android tools/android | tar -x -C "$fixture"
    mkdir -p "$fixture/android/runtime/x86_64" "$fixture/apk-test"
    cp android/runtime/x86_64/libmcsa.so "$fixture/android/runtime/x86_64/"
    curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --retry 3 \
      https://github.com/AnyaSheriff/MCSheriffAnya/releases/download/android-0.2.5-preview/core12-x64.so \
      -o "$fixture/android/runtime/x86_64/libmcsa_core.so"
    python3 - "$fixture/android" <<'PY'
import hashlib, json, sys
from pathlib import Path
root = Path(sys.argv[1])
abi = 'x86_64'
old = json.loads((root/'runtime-pin.json').read_text())
new = json.loads(Path('android/runtime-pin.json').read_text())
assert old['core_revision'] == 11 and new['core_revision'] == 13
assert old['host_api'] == new['host_api'] == 1
r12 = old['updates']['12']
r13 = new['runtimes'][abi]
assert r12['build_id'] == '9435d7dc7a76ccb9dd5d2902e88e0429ca7efa28-r12'
assert r13['build_id'] == '2fc6607f3778c94d3807f747dd0d42467cd6cbc2-r13'
assert r13['core']['sha256'] == 'c6b0318a39eebf74aa2e70099ac997ab409437a0315a1a52fc1b081213eb2bd0'
host = old['runtimes'][abi]['host']
for name, info in [('libmcsa.so', host), ('libmcsa_core.so', r12['runtimes'][abi])]:
    data = (root/'runtime'/abi/name).read_bytes()
    assert len(data) == info['bytes'] and hashlib.sha256(data).hexdigest() == info['sha256']
# У Gradle тестовая цель — максимальная ревизия updates. Исключаем r14.
pin = dict(format=2, api=24, host_api=1, core_revision=12, version=old['version'],
           runtimes={abi:dict(host=host, core=r12['runtimes'][abi], build_id=r12['build_id'])},
           updates={'13':dict(build_id=r13['build_id'], runtimes={abi:r13['core']})})
(root/'runtime-pin.json').write_text(json.dumps(pin, indent=2)+'\n')
PY
    cd "$fixture"
    cp android/runtime-pin.json "$evidence/fixture-pin.json"
    echo "$source_commit" > "$evidence/app-source.txt"
    (cd android && bash gradlew --no-daemon -PapkAbi=x86_64 "-PcoreManifestUrl=$CANDIDATE" \
      :app:assembleDebug :app:assembleDebugAndroidTest)
    cp android/app/build/outputs/apk/debug/app-debug.apk apk-test/app-x86_64-debug.apk
    cp android/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk apk-test/
    sha256sum apk-test/*.apk > "$evidence/fixture-apks.sha256"
    ;;
  device)
    cd "$fixture"
    [[ $(adb get-serialno) =~ ^emulator-[0-9]+$ ]]
    [[ $(adb shell getprop ro.kernel.qemu | tr -d '\r') == 1 ]]
    packages=$(adb shell pm list packages ru.sheriffanya.mcsa | tr -d '\r')
    [[ -z $packages ]]
    sha256sum -c "$evidence/fixture-apks.sha256"
    trap 'if [[ -d apk-device-evidence ]]; then cp -a apk-device-evidence "$evidence/"; fi' EXIT
    export CORE_UPDATE_PIN=android/runtime-pin.json
    bash tools/android/run-emulator-checks.sh
    bash tools/android/run-core-ota-checks.sh
    python3 - <<'PY'
import hashlib, json, os
from pathlib import Path
out = Path('apk-device-evidence')
proof = json.loads((out/'ota/ota-test.json').read_text())
assert proof['manifest_https'] == os.environ['CANDIDATE']
assert proof['module_https'].startswith('https://')
assert proof['apk_sha256'] == hashlib.sha256(Path('apk-test/app-x86_64-debug.apk').read_bytes()).hexdigest()
assert proof['bundled_build'].endswith('-r12') and proof['updated_build'].endswith('-r13')
receipt = dict(api=proof['api'], app='0.2.5-preview emulator fixture',
               sequence=['bundled r12','signed HTTPS r13','UI rollback to bundled r12','recovery and r13'],
               candidate=proof['manifest_https'], apk_sha256=proof['apk_sha256'], status='passed')
(out/'r13-upgrade.json').write_text(json.dumps(receipt, indent=2)+'\n')
print(receipt)
PY
    ;;
  *) echo 'Usage: test-r13-upgrade.sh build|device' >&2; exit 2 ;;
esac
