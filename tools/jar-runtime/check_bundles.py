#!/usr/bin/env python3
"""Проверка Fabric-сборки без своей точки запуска на наших library-probes."""
import argparse
from io import BytesIO
import json
from pathlib import Path
import socket
import subprocess
import tempfile
from zipfile import ZipFile, ZipInfo

from check_libraries import ACTIVE, PROOF, check
from check_server import Check, configure, digest, require, stop_server

LABEL = 'demo_bundle.jar!/META-INF/jars/consumer.jar'
CLIENT_PROBE = {'package': 'test.probe', 'client': ['Hud'], 'mixins': [], 'server': []}


def check_port(port):
    require(26000 <= port <= 29999, 'нужен отдельный тестовый порт 26000..29999')
    with socket.socket() as test:
        test.bind(('127.0.0.1', port))


def bundle(path, consumer, library, copies, probe=None):
    # Вложенные JAR переносим целиком. Потребитель идёт первым и в JSON, и в ZIP.
    children = [('META-INF/jars/consumer.jar', consumer)]
    children.extend((f'META-INF/jars/library-{i}.jar', library) for i in range(copies))
    write_bundle(path, children, probe)


def write_bundle(path, children, probe=None, depends=None):
    metadata = dict(schemaVersion=1, id='demo_bundle', version='1.0.0', environment='server',
                    jars=[{'file': name} for name, _ in children])
    if depends is not None:
        metadata['depends'] = depends
    if probe is not None:
        metadata['mixins'] = ['probe.json']
    with ZipFile(path, 'w') as archive:
        # ZipInfo без текущего времени даёт стабильную контрольную сумму.
        archive.writestr(ZipInfo('fabric.mod.json'), json.dumps(metadata))
        if probe is not None:
            archive.writestr(ZipInfo('probe.json'), json.dumps(probe))
        for name, data in children:
            archive.writestr(ZipInfo(name), data)


def discovery_limits(params, path, consumer, library):
    # 64 вложения не должны вытеснять отдельную библиотеку, идущую последней.
    children = [('META-INF/jars/consumer.jar', consumer)]
    for i in range(63):
        data = BytesIO()
        with ZipFile(data, 'w') as archive:
            archive.writestr(ZipInfo('fabric.mod.json'), json.dumps(dict(
                schemaVersion=1, id=f'blocked_{i}', version='1', mixins=['server.json'])))
        children.append((f'{i}.jar', data.getvalue()))
    write_bundle(path, children)
    folder = path.parent
    (folder/'zz.jar').write_bytes(library)
    bundle(folder/'extra.jar', consumer, library, 1)
    check(*params, 'nested-limit', 1, 'OK  mods/' + LABEL, 'БИБЛИОТЕКА  mods/zz.jar',
          'ОШИБКА  mods/extra.jar — превышен общий лимит', 'Перевод прошли 1 из 65.')
    text = (params[3]/'nested-limit.log').read_text(encoding='utf-8')
    require(text.count('требует Mixin на сервере') == 63 and 'ПРОПУСК' not in text, 'лимит вложений')
    (folder/'extra.jar').unlink()
    for i in range(63):
        (folder/f'file{i}.jar').write_bytes(b'broken')
    check(*params, 'disk-limit', 1, 'ПРОПУСК  mods/zz.jar — сверх лимита 64 JAR',
          'score_library', 'Перевод прошли 0 из 128.')
    for i in range(63):
        (folder/f'file{i}.jar').unlink()
    (folder/'zz.jar').unlink()


def launch(binary, work, env, out, report):
    path = work/'mods/demo_bundle.jar'
    original = path.read_bytes()
    log = out/'active.log'
    check_port(report['port'])
    with log.open('wb') as stream:
        server = subprocess.Popen([binary], cwd=work, env=env, stdin=subprocess.PIPE, stdout=stream,
                                  stderr=subprocess.STDOUT, text=True, start_new_session=True)
    try:
        session = Check(server, report, log)
        session.wait_log('Готово (', timeout=120)
        session.wait_log(PROOF)
        session.wait_log('library tick')
        session.console('plugman list', ACTIVE)
        try:
            path.write_bytes(b'broken')
            session.console('plugman reload score_consumer', 'не читается JAR')
            session.console('plugman list', ACTIVE)
            text = log.read_text(encoding='utf-8')
            require(text.count(PROOF) == 1 and 'перезагружен score_consumer' not in text,
                    'повреждённая сборка не должна перезапускать мод')
        finally:
            path.write_bytes(original)
            require(digest(path) == report['bundles']['together'], 'сборка не восстановлена')
        session.console('plugman reload score_consumer', PROOF, 'перезагружен score_consumer', 'library tick')
        session.console('plugman list', ACTIVE)
        session.console('plugman unload score_consumer', 'score_consumer выгружен')
        session.console('plugman list', 'Загружено (0)')
        session.console('plugman load ' + LABEL, PROOF, 'Загружен score_consumer', 'library tick')
        session.console('plugman list', ACTIVE)
    finally:
        report['active'] = dict(stop=stop_server(server), exit=server.returncode)
    require(report['active'] == dict(stop='stop-and-stdin-eof', exit=0), 'остановка сервера')
    text = log.read_text(encoding='utf-8')
    require('panicked at' not in text and 'unexpected library clock' not in text, 'ошибка выполнения')
    require(text.count(PROOF) == text.count('library tick') == 3, 'ожидалось три запуска потребителя')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--jars', type=Path, required=True, help='папка library-probes')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--port', type=int, default=26957)
    args = parser.parse_args()
    check_port(args.port)
    binary = args.binary.resolve(strict=True)
    consumer = (args.jars/'consumer.jar').read_bytes()
    library = (args.jars/'library.jar').read_bytes()
    args.output.mkdir(parents=True, exist_ok=False)
    report = dict(sha256=digest(binary), port=args.port, bundles={}, checks=[], commands=[], rows=[])
    with tempfile.TemporaryDirectory(prefix='mcsa-bundle-') as name:
        work = Path(name)
        for folder in ('config', 'plugins', 'mods', 'empty-path'):
            (work/folder).mkdir()
        path = work/'mods/demo_bundle.jar'
        params = (binary, work, configure(work, args.port), args.output, report)
        try:
            discovery_limits(params, path, consumer, library)
            external = work/'mods/zz-consumer.jar'
            external.write_bytes(consumer)
            for requirement, status in [('=1.2.3', 0), ('>=2', 1)]:
                write_bundle(path, [('lib.jar', library)], CLIENT_PROBE, {'score_library': requirement})
                expected = 'БИБЛИОТЕКА  mods/demo_bundle.jar!/lib.jar' if not status else 'найдена версия 1.2.3'
                check(*params, f'single-{status}', status, expected, 'Перевод прошли 0 из 2' if status else 'OK  mods/zz-consumer.jar')
            external.unlink()
            for case, override in [('common', {'mixins': ['Shared']}), ('plugin', {'plugin': 'test.probe.Plugin'})]:
                bundle(path, consumer, library, 1, {**CLIENT_PROBE, **override})
                report['bundles'][case] = digest(path)
                check(*params, case, 1, 'ОШИБКА  mods/demo_bundle.jar —', 'требует Mixin на сервере')
                text = (args.output/f'{case}.log').read_text(encoding='utf-8')
                require('demo_bundle.jar!/' not in text and 'score_consumer' not in text and 'score_library' not in text,
                        'вложения отклонённой сборки не должны быть видны')
            for case, copies in [('missing', 0), ('duplicate', 2), ('together', 1)]:
                bundle(path, consumer, library, copies, CLIENT_PROBE if case == 'together' else None)
                report['bundles'][case] = digest(path)
                if copies == 1:
                    check(*params, case, 0, 'OK  mods/' + LABEL, 'score_consumer', 'Перевод прошли 1 из 1')
                else:
                    check(*params, case, 1, 'ОШИБКА  mods/demo_bundle.jar', 'score_library')
            launch(*params)
            require(digest(path) == report['bundles']['together'], 'сборка изменилась')
            report['passed'] = True
        finally:
            (args.output/'result.json').write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding='utf-8')
    print('Проверки Fabric-сборки, перезагрузки и остановки прошли.')


if __name__ == '__main__':
    main()
