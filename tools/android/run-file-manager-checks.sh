#!/usr/bin/env bash
# Проверяем только искусственные папки в новом эмуляторе, не существующие миры.
set -euo pipefail
mkdir -p android-files-evidence
serial="$(adb get-serialno | tr -d '\r')"
[[ "$serial" =~ ^emulator-[0-9]+$ ]]
test "$(adb shell getprop ro.kernel.qemu | tr -d '\r')" = 1
# Без -r: отказываемся от установки поверх существующего приложения.
adb install android/app/build/outputs/apk/debug/app-debug.apk
adb install android/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk
shots=()
if [[ ${GITHUB_ACTIONS:-} == true && $(adb shell getprop ro.build.version.sdk | tr -d '\r') == 36 ]]; then
  shots=(-e mcsaUiShots true)
fi
adb shell am instrument -w -r \
  "${shots[@]}" \
  -e class ru.sheriffanya.mcsa.ServerFileStoreTest,ru.sheriffanya.mcsa.BackupStoreTest,ru.sheriffanya.mcsa.ServerFileUiTest \
  ru.sheriffanya.mcsa.test/androidx.test.runner.AndroidJUnitRunner \
  | tee android-files-evidence/instrumentation.txt
python3 - <<'PY'
import pathlib,re
output=pathlib.Path('android-files-evidence/instrumentation.txt').read_text()
matches=re.findall(r'(?m)^OK \((\d+) tests?\)',output)
assert len(matches)==1 and int(matches[0])>=12, 'Missing file-manager tests'
PY
if grep -Eq '^FAILURES!!!|^INSTRUMENTATION_FAILED|^INSTRUMENTATION_ABORTED' android-files-evidence/instrumentation.txt; then
  exit 1
fi
if (( ${#shots[@]} )); then
  out="${GITHUB_WORKSPACE:?}/ui-shots"
  mkdir -p "$out"
  for name in home settings backups files editor; do
    adb exec-out run-as ru.sheriffanya.mcsa cat "cache/mcsa-$name.png" > "$out/$name.part"
    python3 - "$out/$name.part" <<'PY'
import pathlib,sys
data=pathlib.Path(sys.argv[1]).read_bytes()
if not (data.startswith(b'\x89PNG\r\n\x1a\n') and data.endswith(b'IEND\xaeB`\x82')):
    sys.exit('Missing or incomplete UI screenshot')
PY
    mv "$out/$name.part" "$out/$name.png"
    adb shell run-as ru.sheriffanya.mcsa rm "cache/mcsa-$name.png"
  done
fi
