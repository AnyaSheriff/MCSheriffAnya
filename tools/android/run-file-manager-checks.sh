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
adb shell am instrument -w -r \
  -e class ru.sheriffanya.mcsa.ServerFileStoreTest,ru.sheriffanya.mcsa.BackupStoreTest,ru.sheriffanya.mcsa.ServerFileUiTest \
  ru.sheriffanya.mcsa.test/androidx.test.runner.AndroidJUnitRunner \
  | tee android-files-evidence/instrumentation.txt
python3 - <<'PY'
import pathlib,re
output=pathlib.Path('android-files-evidence/instrumentation.txt').read_text()
matches=re.findall(r'(?m)^OK \((\d+) tests?\)',output)
assert len(matches)==1 and int(matches[0])>=11, 'Missing file-manager tests'
PY
if grep -Eq '^FAILURES!!!|^INSTRUMENTATION_FAILED|^INSTRUMENTATION_ABORTED' android-files-evidence/instrumentation.txt; then
  exit 1
fi
