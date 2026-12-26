#!/usr/bin/env bash
# Только для отдельного задания CI: после fetch-runtime.py вызвать build,
# затем device в новом эмуляторе. Публиковать только android-files-evidence/.
set -euo pipefail
cd "$(dirname "$0")/../.."
[[ ${GITHUB_ACTIONS:-} == true && ${TEST_API:-} =~ ^(24|36)$ ]]
source_commit=ea516b206ce362ac9bf22da8fdf6543a24dc7c36
export CANDIDATE=https://raw.githubusercontent.com/AnyaSheriff/MCSheriffAnya/android-updates/candidate-r15.json
fixture="${RUNNER_TEMP:?}/mcsa-r15-fixture"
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
import hashlib, json, re, sys
from pathlib import Path
root = Path(sys.argv[1])
abi = 'x86_64'
old = json.loads((root/'runtime-pin.json').read_text())
new = json.loads(Path('android/runtime-pin.json').read_text())
assert old['core_revision'] == 11 and new['core_revision'] == 15
assert old['host_api'] == new['host_api'] == 1
r12 = old['updates']['12']
r15 = new['runtimes'][abi]
assert r12['build_id'] == '9435d7dc7a76ccb9dd5d2902e88e0429ca7efa28-r12'
assert re.fullmatch('[0-9a-f]{40}', new['head']) and r15['build_id'] == new['head']+'-r15'
module = Path('android/runtime')/abi/'libmcsa_core.so'
assert module.stat().st_size == r15['core']['bytes'] > 0
assert hashlib.sha256(module.read_bytes()).hexdigest() == r15['core']['sha256']
host = old['runtimes'][abi]['host']
for name, info in [('libmcsa.so', host), ('libmcsa_core.so', r12['runtimes'][abi])]:
    data = (root/'runtime'/abi/name).read_bytes()
    assert len(data) == info['bytes'] and hashlib.sha256(data).hexdigest() == info['sha256']
# У Gradle тестовая цель — максимальная ревизия updates. Оставляем только r15.
pin = dict(format=2, api=24, host_api=1, core_revision=12, version=old['version'],
           runtimes={abi:dict(host=host, core=r12['runtimes'][abi], build_id=r12['build_id'])},
           updates={'15':dict(build_id=r15['build_id'], runtimes={abi:r15['core']})})
(root/'runtime-pin.json').write_text(json.dumps(pin, indent=2)+'\n')

# Только androidTest старого клиента. В 9435d7dc layout 14 даёт FormatMismatch.
test = root/'app/src/androidTest/java/ru/sheriffanya/mcsa/CoreUpdateTest.java'
java = test.read_text()
def insert(anchor, block, *, before=False):
    global java
    line = '            '+anchor+'\n'
    if java.count(line) != 1:
        raise ValueError('Unexpected CoreUpdateTest: '+anchor)
    java = java.replace(line, block+line if before else line+block)

insert('File copy=backups.list().get(0);', '''            File serverRoot=new File(context().getFilesDir(),"server");
            File worldManifest=new File(serverRoot,"world/mcsa-world.json");
            File properties=new File(serverRoot,"config/server.properties"),mcsaProperties=new File(serverRoot,"config/mcsa.properties");
            String originalWorld=ServerSettings.read(worldManifest),originalConfig=ServerSettings.read(properties),originalMcsa=ServerSettings.read(mcsaProperties);
            assertEquals(13,new JSONObject(originalWorld).getJSONObject("save_format").getInt("playerdata_layout"));
            String zipHash=CoreDownload.sha256(copy);
''')
insert('dynamicSettingsUi(activity,true);retained(marker);', '''            JSONObject upgraded=new JSONObject(ServerSettings.read(worldManifest));
            assertEquals(14,upgraded.getJSONObject("save_format").getInt("playerdata_layout"));
            String snapshotId=upgraded.getString("snapshot_id");
            assertTrue(snapshotId.matches("[0-9a-f]{32}"));
            assertFalse(snapshotId.equals(new JSONObject(originalWorld).getString("snapshot_id")));
            File snapshot=new File(serverRoot,"backups/world/"+snapshotId);
            JSONObject receipt=new JSONObject(ServerSettings.read(new File(snapshot,"snapshot.json")));
            assertEquals("complete",receipt.getString("status"));assertEquals(snapshotId,receipt.getString("snapshot_id"));
            assertEquals(13,receipt.getJSONObject("source_profile").getJSONObject("save_format").getInt("playerdata_layout"));
            assertEquals(receipt.getString("entries_sha256"),CoreDownload.sha256(new File(snapshot,"files.jsonl")));
            assertEquals(originalWorld,ServerSettings.read(new File(snapshot,"world/mcsa-world.json")));
            retained(new File(snapshot,"world/apk-persistence-marker"));
            proof.put("storage_before",13).put("storage_after",14).put("snapshot_id",snapshotId).put("snapshot_index_sha256",receipt.getString("entries_sha256"));
''')
restore = '''            assertTrue(HostState.idle());assertEquals(12,store.revision());
            assertEquals(14,new JSONObject(ServerSettings.read(worldManifest)).getJSONObject("save_format").getInt("playerdata_layout"));
            assertEquals(zipHash,CoreDownload.sha256(copy));
            try(InputStream input=new FileInputStream(copy)) { assertNotNull(backups.restore(input)); }
            assertEquals(originalWorld,ServerSettings.read(worldManifest));retained(marker);
            assertEquals(originalConfig,ServerSettings.read(properties));assertEquals(originalMcsa,ServerSettings.read(mcsaProperties));
'''
insert('start(activity,BuildConfig.BUNDLED_CORE_BUILD_ID);stop(activity);', restore+'''            proof.put("r12_zip_restored",true);
''', before=True)
insert('start(activity,BuildConfig.BUNDLED_CORE_BUILD_ID);stop(activity);', '''            retained(marker);assertEquals(originalWorld,ServerSettings.read(worldManifest));
''')
insert('File active=new File(context().getFilesDir(),"core-updates/active");ServerSettings.write(active,"../../server\\n");assertEquals("bundled",store.prepareLaunch().slot);retained(marker);', restore+'''            proof.put("pointer_zip_restored",true);
''')
insert('store.activate(candidate,copy.getName());store.prepareLaunch();store.failed(candidate,true);start(activity,manifest.buildId);stop(activity);', '''            retained(marker);assertEquals(14,new JSONObject(ServerSettings.read(worldManifest)).getJSONObject("save_format").getInt("playerdata_layout"));
''')
test.write_text(java)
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
assert proof['bundled_build'].endswith('-r12') and proof['updated_build'].endswith('-r15')
assert (proof['storage_before'],proof['storage_after']) == (13,14)
assert proof['r12_zip_restored'] and proof['pointer_zip_restored']
receipt = dict(api=proof['api'], app='0.2.5-preview emulator fixture',
               sequence=['bundled r12','signed HTTPS r15, storage 13 → 14','UI rollback, restore r12 ZIP','r12 restart','corruption tests, restore ZIP, r15'],
               snapshot_id=proof['snapshot_id'], snapshot_index_sha256=proof['snapshot_index_sha256'],
               candidate=proof['manifest_https'], apk_sha256=proof['apk_sha256'], status='passed')
(out/'r15-upgrade.json').write_text(json.dumps(receipt, indent=2)+'\n')
print(receipt)
PY
    ;;
  *) echo 'Usage: test-previous-upgrade.sh build|device' >&2; exit 2 ;;
esac
