#!/usr/bin/env python3
"""Сверка вывода нескольких JAR с Java при запуске, замене и повторном открытии мира."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

from check_libraries import LIB, LISTED, check
from check_server import Check, configure, digest, require, stop_server


def results(log, expected, copies):
    # Учитываем порядок внутри каждого мода. Порядок запуска независимых
    # модов не должен влиять на результат отдельного потребителя.
    text = log.read_text(encoding='utf-8')
    require('panicked at' not in text and '/ERROR]' not in text, log.name)
    for name, reference in expected.items():
        marker = f']: [{name}] '
        rows = [line.partition(marker)[2] for line in text.splitlines() if marker in line]
        require(rows == reference * copies[name], f'{log.name} — ответы {name}, получено {len(rows)}')


def launch(binary, work, env, out, report, stage, expected):
    log = out/f'{stage}.log'
    with log.open('wb') as stream:
        server = subprocess.Popen([binary], cwd=work, env=env, stdin=subprocess.PIPE, stdout=stream,
                                  stderr=subprocess.STDOUT, text=True, start_new_session=True)
    copies = dict.fromkeys(expected, 1)
    session = Check(server, report, log)
    try:
        session.wait_log('Готово (', timeout=120)
        session.console('plugman list', f'Загружено ({len(expected)})', LISTED, *expected)
        results(log, expected, copies)
        report['checks'].append(f'{stage} — вывод при запуске')
        for name in (expected if stage == 'fresh' else reversed(expected)):
            session.console(f'plugman reload {name}', f'[{name}] {expected[name][-1]}', f'перезагружен {name}')
            copies[name] += 1
            results(log, expected, copies)
            report['checks'].append(f'{stage} — замена {name}')
    finally:
        report[stage] = dict(stop=stop_server(server), exit=server.returncode)
    require(report[stage] == dict(stop='stop-and-stdin-eof', exit=0), f'остановка {stage}')
    results(log, expected, copies)
    report[stage]['rows'] = {name: n * len(expected[name]) for name, n in copies.items()}


def run(args, report):
    exe = args.binary.resolve(strict=True)
    report['sha256'] = digest(exe)
    cases = {'interface_consumer': ('interface', 1), 'number_consumer': ('number', 19)}
    rejected = [('number', 'decimal', 'StringBuilder.append(D)' if args.java_level == 8 else 'float/double')]
    if args.java_level >= 16:
        cases['record_consumer'] = ('record', 1)
        rejected.append(('record', 'generated', 'ObjectMethods'))
    with tempfile.TemporaryDirectory(prefix='mcsa-extensions-') as name:
        work = Path(name)
        for folder in ('config', 'plugins', 'mods', 'empty-path'):
            (work/folder).mkdir()
        mods = work/'mods'
        library = mods/'zz-lib.jar'
        shutil.copyfile(args.fixtures/'library-probes/library.jar', library)
        env = configure(work, args.port)
        params = (exe, work, env, args.output, report)
        for folder, label, reason in rejected:
            bad = mods/f'{label}.jar'
            shutil.copyfile(args.fixtures/f'{folder}-probes'/bad.name, bad)
            check(*params, label, 1, LIB, f'ОШИБКА  mods/{bad.name}', reason, 'Перевод прошли 0 из 1')
            bad.unlink()
        expected = {}
        for module, (folder, count) in cases.items():
            src = args.fixtures/f'{folder}-probes'
            shutil.copyfile(src/'consumer.jar', mods/f'{module}.jar')
            rows = (src/'expected.txt').read_text(encoding='utf-8').splitlines()
            require(len(rows) == count and all(rows), f'эталон {module}')
            expected[module] = rows
        report['jars'] = {p.name: digest(p) for p in mods.iterdir()}
        ok = [f'OK  mods/{m}.jar' for m in cases]
        check(*params, 'together', 0, LIB, *ok, f'Перевод прошли {len(cases)} из {len(cases)}')
        text = (args.output/'together.log').read_text(encoding='utf-8')
        require(not any(line in text for rows in expected.values() for line in rows), 'моды запущены при проверке')
        launch(*params, 'fresh', expected)
        require((work/'Проба мира').is_dir(), 'нет мира после остановки')
        configure(work, args.port+1)
        launch(*params, 'reopen', expected)
        require(report['jars'] == {p.name: digest(p) for p in mods.iterdir()}, 'изменены JAR')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--fixtures', type=Path, required=True)
    parser.add_argument('--java-level', type=int, default=17, choices=(8, 16, 17, 21, 25))
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--port', type=int, default=26960)
    args = parser.parse_args()
    require(1024 <= args.port <= 65534 and not 25564 <= args.port <= 25567, 'порт для изолированных проверок')
    args.output.mkdir(parents=True, exist_ok=False)
    report = dict(level=args.java_level, checks=[], commands=[], rows=[])
    try:
        run(args, report)
    finally:
        (args.output/'result.json').write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding='utf-8')
    count = sum(sum(report[s]['rows'].values()) for s in ('fresh', 'reopen'))
    print(f'После запуска, замены и перезапуска совпало строк с Java — {count}.')


if __name__ == '__main__':
    main()
