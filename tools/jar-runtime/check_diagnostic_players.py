#!/usr/bin/env python3
"""Проверка событий одного диагностического мода на временном сервере без Java."""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
import shutil
import socket
import subprocess
import tempfile

from check_server import Check, Player, configure, connect, digest, require, schema, stop_server


JOIN = ('play-join', 'player-join')
BREAK = ('before-break', 'after-break')
LEAVE = ('play-leave', 'player-leave')
EVENT = re.compile(r'MCSA-EVENT (' + '|'.join(JOIN + BREAK + LEAVE) + r')(?![\w-])')


class Diagnostic(Check):
    def offset(self):
        return len(self.log.read_text(errors='replace'))

    def events(self, start, peer, expected):
        for marker in expected:
            self.wait_log('MCSA-EVENT ' + marker, start)
        actual = EVENT.findall(self.log.read_text(errors='replace')[start:])
        self.report['actions'].append(dict(version=peer.version, player=peer.name, events=actual))
        require(Counter(actual) == Counter(expected), f'{peer.name}: {actual}, ожидалось {expected}')
        if expected == BREAK:
            require(actual == list(BREAK), 'нарушен порядок BEFORE и AFTER')

    def join(self, port, table, version, nick):
        def factory(sock, data):
            return Player(sock, data, nick, version, self.report['rows'])

        start = self.offset()
        peer = connect(port, table, factory, version=version, username=nick,
                       login_uuid=bytes([version % 256, len(nick)]) * 8)
        self.clients.append(peer)
        self.phase(f'join-{version}')
        self.pump(15, lambda: peer.position)
        self.check_chat()
        self.events(start, peer, JOIN)

    def break_stone(self, actor):
        self.phase(f'break-{actor.version}')
        pos = (0, 100, 2)
        offsets = [len(c.records) for c in self.clients]
        self.command('setblock 0 100 2 stone')
        self.pump(5, lambda: all(c.states(n, pos) and c.states(n, pos)[-1] != 0
                                 for c, n in zip(self.clients, offsets)))
        offsets = [len(c.records) for c in self.clients]
        start = self.offset()
        actor.mine(pos)
        self.pump(5, lambda: all(c.states(n, pos) and c.states(n, pos)[-1] == 0
                                 for c, n in zip(self.clients, offsets)))
        marker = f'DIAGNOSTIC_AIR_{actor.version}'
        self.command('execute if block 0 100 2 air run say ' + marker)
        self.pump(5, lambda: all(c.has(marker) for c in self.clients))
        self.events(start, actor, BREAK)

    def test(self, port, tables):
        self.wait_log('Готово (', timeout=120)
        self.console('plugman list', 'Загружено (1)')
        self.join(port, tables[777], 777, 'AliceTest')
        self.join(port, tables[774], 774, 'BobTest')
        self.phase('prepare')
        self.command('fill -4 99 -4 4 99 4 stone', 'fill -4 100 -4 4 104 4 air',
                     'tp AliceTest 0.5 100 0.5 0 0', 'tp BobTest 0.5 100 -0.5 0 0')
        self.pump(6, lambda: all(c.position[1] == 100 for c in self.clients))
        self.check_chat()
        for peer in self.clients:
            self.break_stone(peer)
        while self.clients:
            peer = self.clients.pop(0)
            start = self.offset()
            peer.sock.close()
            self.events(start, peer, LEAVE)
        self.console('plugman list', 'Загружено (1)')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--jar', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--port', type=int, required=True)
    parser.add_argument('--schema777', type=Path, required=True)
    parser.add_argument('--schema774', type=Path, required=True)
    args = parser.parse_args()
    require(26000 <= args.port < 30000, 'нужен отдельный тестовый порт 26000–29999')
    tables = {777: schema(args.schema777, 777), 774: schema(args.schema774, 774)}
    with socket.socket() as test:
        test.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        test.bind(('127.0.0.1', args.port))
    report = dict(status='fail', sha256=digest(args.binary), jar_sha256=digest(args.jar),
                  port=args.port, checks=[], commands=[], rows=[], actions=[])
    args.output.mkdir(parents=True, exist_ok=False)
    log = args.output/'server.log'
    with tempfile.TemporaryDirectory(prefix='mcsa-diagnostic-') as name:
        work = Path(name)
        for folder in ('config', 'plugins', 'mods', 'empty-path'):
            (work/folder).mkdir()
        jar = work/'mods/diagnostic.jar'
        shutil.copyfile(args.jar, jar)
        env = configure(work, args.port)
        with log.open('wb') as stream:
            server = subprocess.Popen([str(args.binary.resolve())], cwd=work, env=env, text=True,
                                      stdin=subprocess.PIPE, stdout=stream, stderr=subprocess.STDOUT,
                                      start_new_session=True)
        session = Diagnostic(server, report, log)
        try:
            try:
                session.test(args.port, tables)
            finally:
                report['stop'] = stop_server(server)
            require(report['stop'] == 'stop-and-stdin-eof' and server.returncode == 0, 'остановка сервера')
            text = log.read_text(errors='replace')
            require('panicked at' not in text and 'Остановка сервера' in text
                    and 'Мир сохранён' in text.partition('Остановка сервера')[2], 'ошибка при остановке')
            require(Counter(EVENT.findall(text)) == Counter((JOIN + BREAK + LEAVE) * 2),
                    'лишние или пропущенные события за весь запуск')
            require(digest(jar) == report['jar_sha256'], 'изменился файл мода')
            report['status'] = 'pass'
        finally:
            for peer in session.clients:
                peer.sock.close()
            report['exit'] = server.returncode
            report['counts'] = Counter(EVENT.findall(log.read_text(errors='replace')))
            (args.output/'result.json').write_text(json.dumps(report, ensure_ascii=False, indent=2))
    print('777, 774: вход, разрушение блока и выход; 12 событий, сервер остановлен')


if __name__ == '__main__':
    main()
