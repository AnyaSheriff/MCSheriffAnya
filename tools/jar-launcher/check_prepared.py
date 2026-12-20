#!/usr/bin/env python3
"""Два запуска нативного сервера с одной переведённой командой и пустым PATH."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'jar-runtime'))
from check_server import Check, Player, configure, connect, digest, require, schema, stop_server


def start(args, work, protocols, attempt):
    report = {'checks': [], 'rows': [], 'commands': []}
    log = args.output / f'run-{attempt}.log'
    port = args.port + attempt
    env = configure(work, port)
    with log.open('wb') as stream:
        server = subprocess.Popen([args.binary], cwd=work, stdin=subprocess.PIPE, stdout=stream,
                                  stderr=subprocess.STDOUT, text=True, env=env, start_new_session=True)
    session = Check(server, report, log)
    try:
        session.wait_log('Готово (', timeout=120)
        session.console('plugman list', 'java-command 1.0')
        session.console('plugman info java-command', '/javahello')
        session.console('javahello', 'Команда из Java работает')
        for index, version in enumerate((774, 777) if not attempt else (777, 774)):
            name = ('AliceTest', 'BobTest')[index]

            def factory(sock, table, nick=name, v=version):
                return Player(sock, table, nick, v, report['rows'])

            peer = connect(port, protocols[version], factory, version=version, username=name,
                           login_uuid=bytes([version % 256, len(name)]) * 8)
            session.clients.append(peer)
            session.pump(15, lambda: peer.position)
            session.phase(f'cmd-{version}')
            peer.command('javahello')
            session.pump(7, lambda: peer.has('Команда из Java работает'))
            session.check_chat()
            require(not any(c.has('Команда из Java работает') for c in session.clients if c != peer),
                    'Ответ команды попал к другому игроку')
            report['checks'].append(f'player {version}')
    finally:
        for peer in session.clients:
            peer.sock.close()
        report['stop'] = stop_server(server)
        report['exit'] = server.returncode
        (args.output / f'report-{attempt}.json').write_text(json.dumps(report, ensure_ascii=False), encoding='utf-8')
    require(report['stop'] == 'stop-and-stdin-eof' and not report['exit'], 'Некорректная остановка')
    print(attempt, report['checks'], report['stop'], flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('binary', 'prepared', 'schema774', 'schema777', 'output'):
        parser.add_argument('--' + key, required=True, type=lambda s: Path(s).resolve())
    parser.add_argument('--port', type=int, required=True)
    args = parser.parse_args()
    require(26000 <= args.port < 29999, 'Нужны два отдельных тестовых порта')
    protocols = {774: schema(args.schema774, 774), 777: schema(args.schema777, 777)}
    args.output.mkdir(parents=True)
    with tempfile.TemporaryDirectory(prefix='mcsa-prepared-') as name:
        work = Path(name)
        for folder in ('config', 'plugins', 'mods', 'empty-path'):
            (work / folder).mkdir()
        target = work / 'plugins/java-command'
        original = {key: digest(args.prepared / key) for key in ('plugin.wasm', 'plugin.toml')}
        target.mkdir()
        for key in original:
            shutil.copyfile(args.prepared / key, target / key)
        for attempt in range(2):
            start(args, work, protocols, attempt)
            require(all(digest(target / key) == value for key, value in original.items()), 'Компонент изменился')
            require(not list(work.rglob('*.jar')), 'При запуске появился JAR')


if __name__ == '__main__':
    main()
