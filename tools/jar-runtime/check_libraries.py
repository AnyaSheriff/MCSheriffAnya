#!/usr/bin/env python3
"""Отдельный JAR библиотеки, проверка вызовов до запуска и замена после перезапуска."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

from check_server import Check, configure, digest, require, stop_server

PROOF = 'library proof/score_library/true/152489351/Mira-de7cf1da'
LIB = 'БИБЛИОТЕКА  mods/zz-lib.jar — Fabric score_library 1.2.3'
ACTIVE = 'Загружено (1): score_consumer'
LISTED = 'Библиотеки Fabric без точки запуска (1): score_library'


def check(binary, work, env, out, report, name, status, *strings):
    snapshot = {p.name: digest(p) for p in (work/'mods').iterdir()}
    before = set(work.iterdir())
    proc = subprocess.run([binary, '--check-jars'], cwd=work, env=env, timeout=30,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, encoding='utf-8')
    (out/f'{name}.log').write_text(proc.stdout, encoding='utf-8')
    require(proc.returncode == status and PROOF not in proc.stdout, name)
    require(before == set(work.iterdir()), 'проверка создала файлы сервера')
    require(snapshot == {p.name: digest(p) for p in (work/'mods').iterdir()}, 'изменены JAR')
    for text in strings:
        require(text in proc.stdout, f'{name} — нет {text}')
        report['checks'].append(f'{name} {text}')


def launch(binary, work, env, out, report, name, instances):
    log = out/f'{name}.log'
    with log.open('wb') as stream:
        server = subprocess.Popen([binary], cwd=work, env=env, stdin=subprocess.PIPE, stdout=stream,
                                  stderr=subprocess.STDOUT, text=True, start_new_session=True)
    session = Check(server, report, log)
    try:
        session.wait_log('Готово (', timeout=120)
        if instances:
            session.wait_log(PROOF)
            session.wait_log('library tick')
            session.console('plugman list', ACTIVE, LISTED)
            if instances == 3:
                session.console('plugman load zz-lib.jar', 'библиотека без точки запуска')
                # Одинаковые имена в mods/ и plugins/ требуют явного выбора по id.
                duplicate = work/'plugins/zz-lib.jar'
                duplicate.write_bytes(b'broken')
                session.console('plugman load zz-lib.jar', 'несколько JAR с таким именем')
                duplicate.unlink()
                # До перезапуска используется прежняя копия библиотеки.
                (work/'mods/zz-lib.jar').write_bytes(b'broken')
                session.console('plugman reload score_consumer', PROOF, 'перезагружен score_consumer')
                session.console('plugman unload score_consumer', 'score_consumer выгружен')
                session.console('plugman list', 'Загружено (0)', LISTED)
                # Файл потребителя называется как id библиотеки. По её имени
                # и псевдониму нельзя случайно запустить другой мод.
                for alias in ('score_library', 'legacy_score', 'zz-lib'):
                    session.console('plugman load ' + alias, 'библиотека без точки запуска')
                session.console('plugman list', 'Загружено (0)', LISTED)
                session.console('plugman load score_consumer', PROOF, 'Загружен score_consumer')
                session.console('plugman list', ACTIVE, LISTED)
        else:
            session.console('plugman list', 'Загружено (0)')
    finally:
        report[name] = dict(stop=stop_server(server), exit=server.returncode)
    require(report[name] == dict(stop='stop-and-stdin-eof', exit=0), f'остановка {name}')
    text = log.read_text(encoding='utf-8')
    require('panicked at' not in text and 'unexpected library clock' not in text, name)
    require(text.count(PROOF) == instances, f'число вызовов библиотеки {name}')
    require(text.count('library tick') <= instances, 'повторный вызов одноразовой проверки')
    if not instances:
        require(LISTED not in text and 'score_library' in text, 'после перезапуска осталась библиотека')
    report['checks'].append(f'{name} выполнено {instances}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--jars', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--port', type=int, default=26954)
    args = parser.parse_args()
    require(1024 <= args.port <= 65533 and not 25563 <= args.port <= 25567, 'порт для изолированных проверок')
    args.output.mkdir(parents=True, exist_ok=False)
    exe = args.binary.resolve(strict=True)
    report = dict(sha256=digest(exe), checks=[], commands=[], rows=[])
    with tempfile.TemporaryDirectory(prefix='mcsa-library-') as name:
        work = Path(name)
        for folder in ('config', 'plugins', 'mods', 'empty-path'):
            (work/folder).mkdir()
        consumer = work/'mods/score_library.jar'
        library = work/'mods/zz-lib.jar'
        env = configure(work, args.port)
        params = (exe, work, env, args.output, report)
        try:
            shutil.copyfile(args.jars/'consumer.jar', consumer)
            check(*params, 'missing', 1, 'ОШИБКА  mods/score_library.jar', 'score_library', 'Перевод прошли 0 из 1')
            shutil.copyfile(args.jars/'library.jar', library)
            consumer.unlink()
            check(*params, 'alone', 0, LIB, 'Найдены только библиотеки.')
            shutil.copyfile(args.jars/'negative/consumer.jar', consumer)
            check(*params, 'unsupported', 1, LIB, 'ОШИБКА  mods/score_library.jar', 'System.currentTimeMillis',
                  'Перевод прошли 0 из 1')
            shutil.copyfile(args.jars/'consumer.jar', consumer)
            check(*params, 'together', 0, LIB, 'OK  mods/score_library.jar', 'Перевод прошли 1 из 1')
            launch(*params, 'active', 3)
            configure(work, args.port+1)
            launch(*params, 'broken', 0)
            shutil.copyfile(args.jars/'library.jar', library)
            configure(work, args.port+2)
            launch(*params, 'restored', 1)
            for dst, src in ((consumer, 'consumer.jar'), (library, 'library.jar')):
                require(digest(dst) == digest(args.jars/src), f'изменился {src}')
        finally:
            (args.output/'result.json').write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding='utf-8')
    print(f"Проверки библиотеки и перезапуска прошли ({len(report['checks'])}).")


if __name__ == '__main__':
    main()
