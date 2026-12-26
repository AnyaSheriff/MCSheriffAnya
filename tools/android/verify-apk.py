"""Проверяет только наш собранный APK: ABI, точные байты runtime и наличие classes."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import struct
import zipfile


MACHINES = {'armeabi-v7a': 40, 'arm64-v8a': 183, 'x86_64': 62}
FILES = 'libmcsa_files.so'
JNI = 'Java_ru_sheriffanya_mcsa_NativeFileOps_renameNoReplace'
inspect_elf = runpy.run_path(str(Path(__file__).with_name('verify-native.py')))['inspect']


def inspect_files(binary, abi):
    info = inspect_elf(binary, MACHINES[abi], library=True)
    # Ищем определённую экспортируемую функцию в SHT_DYNSYM, а не просто строку.
    small = info['bits'] == 32
    offset, = struct.unpack_from('<I' if small else '<Q', binary, 32 if small else 40)
    stride, count = struct.unpack_from('<HH', binary, 46 if small else 58)
    section = struct.Struct('<10I' if small else '<IIQQQQIIQQ')
    symbol = struct.Struct('<IIIBBH' if small else '<IBBHQQ')
    assert stride == section.size and offset + count * stride <= len(binary)
    sections = [section.unpack_from(binary, offset + i * stride) for i in range(count)]
    dynsym, = [s for s in sections if s[1] == 11]
    strings = sections[dynsym[6]]
    assert strings[1] == 3 and strings[4] + strings[5] <= len(binary)
    names = binary[strings[4]:strings[4] + strings[5]]
    assert dynsym[9] == symbol.size and dynsym[4] + dynsym[5] <= len(binary)
    for entry in symbol.iter_unpack(memoryview(binary)[dynsym[4]:dynsym[4] + dynsym[5]]):
        if names.startswith(JNI.encode() + b'\0', entry[0]):
            kind, visibility, index = entry[3:] if small else entry[1:4]
            assert kind == 0x12 and visibility & 3 == 0 and 0 < index < count, JNI
            assert sections[index][2] & 4, 'JNI outside executable section'
            return {**info, 'jni': JNI}
    raise ValueError(f'{abi}: missing JNI export {JNI}')


def main(path, abi, *, legacy=False):
    repo = Path(__file__).resolve().parents[2]
    pin = json.loads((repo / 'android/runtime-pin.json').read_text())
    with zipfile.ZipFile(path) as archive:
        names = archive.namelist()
        assert len(names) == len(set(names)) and 'AndroidManifest.xml' in names and 'classes.dex' in names
        native = [name for name in names if name.startswith('lib/') and not name.endswith('/')]
        expected={'libmcsa.so':pin['runtimes'][abi]['host'],'libmcsa_core.so':pin['runtimes'][abi]['core']} if pin.get('format')==2 else {'libmcsa.so':pin['runtimes'][abi]}
        prefix = f'lib/{abi}/'
        libraries = set(expected) if legacy else set(expected) | {FILES}
        assert set(native) == {prefix + name for name in libraries}, native
        if not legacy:
            files = inspect_files(archive.read(prefix + FILES), abi)
        for name,info in expected.items():
            binary=archive.read('lib/'+abi+'/'+name)
            assert len(binary)==info['bytes'] and hashlib.sha256(binary).hexdigest()==info['sha256']
    result = {'apk': path.name, 'bytes': path.stat().st_size, 'sha256': hashlib.sha256(path.read_bytes()).hexdigest(), 'abi': abi, 'runtime_hashes':{name:info['sha256'] for name,info in expected.items()}, 'native_run': pin['run_id'], 'native_head': pin['head']}
    if not legacy:
        result['files_library'] = files
    path.with_suffix('.receipt.json').write_text(json.dumps(result, indent=2) + '\n')
    print(json.dumps(result))


if __name__ == '__main__':
    if not __debug__:
        raise SystemExit('Verification requires Python assertions')
    parser = argparse.ArgumentParser()
    parser.add_argument('path', type=Path)
    parser.add_argument('abi', choices=MACHINES)
    parser.add_argument('--legacy', action='store_true', help='только старые APK без libmcsa_files.so')
    main(**vars(parser.parse_args()))
