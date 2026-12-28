#!/usr/bin/env python3
"""Проверка порядка наблюдателей из двух конфигураций Mixin и границы в 16 классов."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
from zipfile import ZipFile, ZipInfo

from check_bundles import check_port
from check_injections import EVENT, MAIN, NEGATIVE, OBSERVER, REASONS, STUBS
from check_libraries import check
from check_server import Check, configure, digest, require, stop_server


# Порядок в метаданных обратен сортировке имён и порядку записей ZIP.
CONFIGS = ('z.json', 'a.json')
OWNERS = tuple(f'Observer{i:02}' for i in range(16, 0, -1))
TICK = [f'{phase} {owner}' for phase in ('head', 'return') for owner in OWNERS]


def compile_sources(javac, root):
    classes = root/'classes'
    classes.mkdir()
    bodies = {**STUBS, 'probe.Main': MAIN}
    for owner in (*OWNERS, 'Extra', 'Invalid'):
        body = OBSERVER.replace('TickObserver', owner)
        for phase in ('head', 'return'):
            body = body.replace(f'tick probe {phase}', f'tick probe {phase} {owner}')
        if owner == 'Invalid':
            body = body.replace(*NEGATIVE['unknown-at'])
        bodies['probe.' + owner] = body
    sources = []
    for name, body in bodies.items():
        source = root/(name.replace('.', '/') + '.java')
        source.parent.mkdir(parents=True, exist_ok=True)
        source.write_text(f'package {name.rsplit(".", 1)[0]};\n{body}\n', encoding='utf-8')
        sources.append(source)
    subprocess.run([javac, '-proc:none', '--release', '17', '-classpath', classes,
                    '-d', classes, *sources], cwd=root, check=True, timeout=60)
    return classes


def write_probe(path, classes, owners, options=None):
    metadata = dict(schemaVersion=1, id='tick_probe', version='1.0.0', environment='server',
                    entrypoints={'main': ['probe.Main']}, mixins=CONFIGS)
    with ZipFile(path, 'w') as archive:
        archive.writestr(ZipInfo('fabric.mod.json'), json.dumps(metadata))
        for name, group in zip(reversed(CONFIGS), (owners[8:], owners[:8])):
            # Даже при обратном порядке ключей сначала выполняется список mixins.
            config = {'package': 'probe', 'server': group[4:], 'mixins': group[:4], 'required': True}
            index = CONFIGS.index(name)
            config['injectors'] = {'defaultRequire': index, 'maxShiftBy': (1, 5)[index]}
            config['overwrites'] = {'requireAnnotations': True, 'conformVisibility': False}
            if name == CONFIGS[-1] and options:
                config.update(options)
            archive.writestr(ZipInfo(name), json.dumps(config))
        for owner in sorted({'Main', *owners} - {'Missing'}):
            name = f'probe/{owner}.class'
            archive.writestr(ZipInfo(name), (classes/name).read_bytes())


def verify_order(text, report):
    require('panicked at' not in text, 'паника сервера')
    events = EVENT.findall(text)
    require(events[:1] == ['init'] and events.count('init') == 2, 'ожидалось два запуска')
    split = events.index('init', 1)
    for stage, sequence in [('startup', events[1:split]), ('reload', events[split+1:])]:
        ticks, remainder = divmod(len(sequence), len(TICK))
        require(ticks >= 3 and not remainder, f'{stage}: получено {len(sequence)} событий')
        for i in range(ticks):
            actual = sequence[i*len(TICK):(i+1)*len(TICK)]
            require(actual == TICK, f'{stage}: порядок на такте {i+1}: {actual}')
        report['active'][stage] = ticks


def launch(binary, work, env, out, report):
    log = out/'active.log'
    check_port(report['port'])
    with log.open('wb') as stream:
        server = subprocess.Popen([binary], cwd=work, env=env, stdin=subprocess.PIPE, stdout=stream,
                                  stderr=subprocess.STDOUT, text=True, start_new_session=True)
    try:
        session = Check(server, report, log)
        session.wait_log('Готово (', timeout=120)
        session.wait_log('tick probe init')
        for reload in (False, True):
            if reload:
                session.console('plugman reload tick_probe', 'tick probe init', 'перезагружен tick_probe')
            session.console('plugman list', 'Загружено (1): tick_probe')
            for _ in range(3):
                offset = len(log.read_text(encoding='utf-8', errors='replace'))
                session.wait_log('tick probe ' + TICK[-1], offset)
    finally:
        report['active'] = dict(stop=stop_server(server), exit=server.returncode)
    require(report['active'] == dict(stop='stop-and-stdin-eof', exit=0), 'остановка сервера')
    verify_order(log.read_text(encoding='utf-8'), report)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--port', type=int, default=26960)
    parser.add_argument('--javac', default='javac')
    args = parser.parse_args()
    check_port(args.port)
    binary = args.binary.resolve(strict=True)
    javac = Path(args.javac).resolve(strict=True) if '/' in args.javac else args.javac
    args.output.mkdir(parents=True, exist_ok=False)
    report = dict(sha256=digest(binary), port=args.port, jars={}, checks=[], commands=[], rows=[],
                  expected_tick=TICK, passed=False)
    with tempfile.TemporaryDirectory(prefix='mcsa-observer-order-') as name:
        root = Path(name)
        work = root/'server'
        for folder in ('config', 'plugins', 'mods', 'empty-path'):
            (work/folder).mkdir(parents=True)
        path = work/'mods/tick_probe.jar'
        params = (binary, work, configure(work, args.port), args.output, report)
        try:
            classes = compile_sources(javac, root)
            bad_options = {
                'count': ({'injectors': {'defaultRequire': 2}}, 'injectors.defaultRequire'),
                'shift': ({'injectors': {'maxShiftBy': 6}}, 'injectors.maxShiftBy'),
                'custom': ({'injectors': {'injectionPoints': ['probe.Extra']}}, 'параметр injectors'),
                'overwrite': ({'overwrites': {'other': True}}, 'параметр overwrites'),
                'plugin': ({'plugin': 'probe.Extra'}, 'требуется plugin'),
                'refmap': ({'refmap': 'test.json'}, 'требуется refmap'),
            }
            for case, (options, reason) in bad_options.items():
                write_probe(path, classes, OWNERS, options)
                report['jars'][case] = digest(path)
                check(*params, case, 1, 'ОШИБКА  mods/tick_probe.jar', 'mixins[1]', reason, 'Перевод прошли 0 из 1')
                require(not EVENT.search((args.output/f'{case}.log').read_text(encoding='utf-8')), case)
            cases = {
                'duplicate': OWNERS[:-1] + (OWNERS[0],),
                'missing': OWNERS[:-1] + ('Missing',),
                'invalid': OWNERS[:-1] + ('Invalid',),
                'overflow': OWNERS + ('Extra',),
                'valid': OWNERS,
            }
            for case, owners in cases.items():
                write_probe(path, classes, owners)
                report['jars'][case] = digest(path)
                if case == 'valid':
                    check(*params, case, 0, 'OK  mods/tick_probe.jar', 'tick_probe', 'Перевод прошли 1 из 1')
                else:
                    reason = {'invalid': REASONS['unknown-at'], 'missing': 'не найден класс probe/Missing',
                              'overflow': 'до 16 наблюдателей', 'duplicate': 'повтор наблюдателя'}
                    check(*params, case, 1, 'ОШИБКА  mods/tick_probe.jar', 'Перевод прошли 0 из 1',
                          reason[case])
                text = (args.output/f'{case}.log').read_text(encoding='utf-8')
                require(not EVENT.search(text), f'{case}: запуск во время проверки')
            launch(*params)
            require(digest(path) == report['jars']['valid'], 'изменился файл пробы')
            report['passed'] = True
        finally:
            (args.output/'result.json').write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding='utf-8')
    print('Проверены порядок HEAD/RETURN для 16 классов, перезагрузка, остановка и десять отказов.')


if __name__ == '__main__':
    main()
