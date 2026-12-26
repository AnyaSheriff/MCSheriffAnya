#!/usr/bin/env bash
# Только для нового эмулятора GitHub Actions. Запуск из корня проекта.
set -euo pipefail
die() { echo "$*" >&2; exit 1; }
[[ $# == 2 ]] || die "Usage: bash $0 old-x64.apk new-x64.apk"
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_ENVIRONMENT:-} == github-hosted ]] || die 'GitHub-hosted CI only'
pkg=ru.sheriffanya.mcsa
cert=26c4d967b3a230ebeff06ddf8807e85143a2d5917bd6ff4f624c35582dbdf3b6
out=android-files-evidence/signed-upgrade
mkdir -p android-files-evidence
mkdir "$out"
trap 'echo "Failed at line $LINENO" >&2' ERR
sdk=${ANDROID_HOME:-${ANDROID_SDK_ROOT:?}}
bt=$(find "$sdk/build-tools" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1)
check_apk() {
    local apk code=$2 signers
    apk=$(realpath -e -- "$1")
    [[ -f $apk ]]
    "$bt/apksigner" verify --print-certs "$apk" > "$out/$code-cert.txt"
    signers=$(grep -E '^Signer #[0-9]+ certificate SHA-256 digest:' "$out/$code-cert.txt")
    [[ $signers == "Signer #1 certificate SHA-256 digest: $cert" ]] || die 'Unexpected signer'
    "$bt/aapt" dump badging "$apk" > "$out/$code-badging.txt"
    grep -F "package: name='$pkg' versionCode='$code'" "$out/$code-badging.txt"
    grep -Ex "native-code: 'x86_64'[[:space:]]*" "$out/$code-badging.txt"
    sha256sum < "$apk" > "$out/$code.sha256"
}
check_apk "$1" 7
check_apk "$2" 8

serial=$(adb get-serialno)
[[ $serial =~ ^emulator-[0-9]+$ ]] || die 'Expected a local emulator'
dev() { adb -s "$serial" "$@"; }
shell() { dev shell "$@" | tr -d '\r'; }
[[ $(shell getprop ro.kernel.qemu) == 1 && $(shell getprop ro.product.cpu.abi) == x86_64 ]]
[[ $(shell getprop sys.boot_completed) == 1 ]]
shell getprop ro.build.fingerprint > "$out/fingerprint.txt"
shell pm list packages -u > "$out/initial-packages.txt"
grep -Fxq package:android "$out/initial-packages.txt"
if grep -Fxq "package:$pkg" "$out/initial-packages.txt"; then die 'Existing installation'; fi

install_apk() {
    local code=$1 apk=$2
    shift 2
    [[ $(sha256sum < "$apk") == "$(cat "$out/$code.sha256")" ]]
    dev install "$@" "$apk" | tr -d '\r' | tee "$out/$code-install.txt"
    grep -Fxq Success "$out/$code-install.txt"
    shell dumpsys package "$pkg" > "$out/$code-package.txt"
    grep -E "^[[:space:]]*versionCode=$code( |$)" "$out/$code-package.txt"
    grep -E '^[[:space:]]*primaryCpuAbi=x86_64$' "$out/$code-package.txt"
    sed -nE 's/^[[:space:]]*firstInstallTime=([0-9].*)$/\1/p' "$out/$code-package.txt" > "$out/$code-time.txt"
    test -s "$out/$code-time.txt"
}

launch() {
    local code=$1 pid sample
    shell am start -W -n "$pkg/.MainActivity" > "$out/$code-launch.txt"
    grep -Fxq 'Status: ok' "$out/$code-launch.txt"
    pid=$(shell pidof "$pkg")
    [[ $pid =~ ^[0-9]+$ ]]
    for sample in 1 2 3; do
        sleep 2
        [[ $(shell pidof "$pkg") == "$pid" ]]
        shell dumpsys activity activities | grep -E '(mResumedActivity|topResumedActivity|ResumedActivity:)' \
            > "$out/$code-resumed-$sample.txt"
        grep -F "$pkg/.MainActivity" "$out/$code-resumed-$sample.txt"
        echo "$pid" >> "$out/$code-pids.txt"
    done
    dev exec-out screencap -p > "$out/$code.png"
    test -s "$out/$code.png"
}

markers=(files/server/world/upgrade-marker files/server/config/upgrade-marker files/backups/upgrade-marker.zip)
verify_data() {
    local stage=$1 i
    for i in "${!markers[@]}"; do
        dev exec-out run-as "$pkg" cat "${markers[i]}" > "$out/$stage-$i.bin"
        cmp "$out/expected-$i.bin" "$out/$stage-$i.bin"
    done
}

install_apk 7 "$1"
shell run-as "$pkg" mkdir -p files/server/world files/server/config files/backups
printf 'world-%s\n' "${GITHUB_RUN_ID:?}" > "$out/expected-0.bin"
printf 'config-%s\n' "$GITHUB_RUN_ID" > "$out/expected-1.bin"
python3 - "$out" <<'PY'
from pathlib import Path
from zipfile import ZipFile
import sys
out = Path(sys.argv[1])
with ZipFile(out/'expected-2.bin', 'x') as archive:
    for i, folder in enumerate(('world', 'config')):
        archive.write(out/f'expected-{i}.bin', f'{folder}/upgrade-marker')
PY
for i in "${!markers[@]}"; do
    dev shell -T "run-as $pkg sh -c 'cat > ${markers[i]}'" < "$out/expected-$i.bin"
done
launch 7
shell am force-stop "$pkg"
[[ -z $(shell pidof "$pkg" || true) ]]
verify_data before
install_apk 8 "$2" -r
cmp "$out/7-time.txt" "$out/8-time.txt"
verify_data installed
launch 8
verify_data launched
echo 'PASS: signed 7 -> 8, firstInstallTime, world, config, backup ZIP, resumed MainActivity' | tee "$out/result.txt"
