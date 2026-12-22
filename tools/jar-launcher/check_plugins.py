#!/usr/bin/env python3
"""Чёрный ящик для server.jar. Передавайте только собственные пробы, они исполняются без песочницы."""
import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'jar-runtime'))
from check_server import Check, configure, digest, require, schema, stop_server, string, varint

PROBE = 'Проба JVM.jar'
SELECTED = ('welcome-1.0.jar', 'access.jar', 'scheduled.jar', 'hints.jar', 'order-b.jar', PROBE)
MODES = ('mixed', 'all', 'default', 'wrong-name', 'disabled', 'no-launcher')


def state(path):
    if not path.is_file():
        return []
    return path.read_text(encoding='utf-8').splitlines()


class JvmCheck(Check):
    def states(self, path, expected):
        want = [f'{s} {self.server.pid}' for s in expected]
        deadline = time.monotonic() + 6
        while state(path) != want:
            require(self.server.poll() is None and time.monotonic() < deadline,
                    f'состояние плагина {state(path)}, ожидалось {want}')
            time.sleep(.04)
        self.report['checks'].append('/'.join(expected))

    def trusted(self, path):
        self.wait_log('Включены доверенные плагины JVM')
        self.console('plugman list', 'jvmprobe 1.0 (JAR Bukkit JVM, ' + PROBE + ')',
                     'jarwelcome 1.0 (JAR Bukkit JVM, welcome-1.0.jar)', 'tunnels 1.0 (JAR Fabric,')
        self.states(path, ['load', 'enable', 'task'])
        self.console('jvmp toggle', 'Привет из JVM/Console/jvmprobe/jvmp/1/true')
        self.console('tunnels', 'tunnels/Console/0')

    def reload_probe(self, path, joined):
        history = ['load', 'enable', 'task']
        if joined:
            history.extend(['join-AliceTest', 'join-BobTest'])
            for name in ('AliceTest', 'BobTest'):
                history.extend([f'world-{name}-world-world_nether', f'world-{name}-world_nether-world'])
            history.extend(['disable', 'load', 'enable', 'task', 'quit-BobTest', 'quit-AliceTest'])
        self.states(path, history)
        self.console('jvmprobe toggle', 'Привет из JVM/Console/jvmprobe/jvmprobe/2/false')
        # Ошибка в onEnable нового экземпляра не затрагивает старый.
        reject = path.with_name('reject')
        reject.touch()
        self.console('plugman reload jvmprobe', 'старая версия продолжает работать')
        reject.unlink()
        self.console('jvmp', 'Привет из JVM/Console/jvmprobe/jvmp/3/false')
        history.extend(['load', 'enable', 'disable'])
        self.states(path, history)
        self.console('plugman reload jvmprobe', 'перезагружен jvmprobe')
        history.extend(['load', 'enable', 'disable', 'task'])
        self.states(path, history)
        self.console('jvmp', 'Привет из JVM/Console/jvmprobe/jvmp/1/false')
        signal = path.with_name('read-on-disable')
        signal.touch()
        self.console('plugman unload jvmprobe', 'jvmprobe выгружен')
        signal.unlink()
        history.extend(['disabled-world-read', 'disable'])
        self.states(path, history)
        self.console('plugman load jvmprobe', 'Загружен jvmprobe')
        history.extend(['load', 'enable', 'task'])
        self.states(path, history)

        for fault in ('throw', 'timeout'):
            self.console('jvmp ' + fault, 'Команда JAR завершилась с ошибкой')
            if fault == 'timeout':
                history.append('interrupted')
            history.append('disable')
            self.states(path, history)
            self.console('plugman load jvmprobe', 'Загружен jvmprobe')
            history.extend(['load', 'enable', 'task'])
            self.states(path, history)

    def verify_clients(self):
        for peer in self.clients:
            def packets(name):
                return [bytes.fromhex(r['hex']) for r in peer.rows
                        if r['peer'] == peer.name and r.get('packet') == name]

            headers = [p for p in packets('playerlist_header') if b'JvmHeader' in p]
            require(len(headers) == 1 and b'JvmFooter' in headers[0] and b'<shadow' not in headers[0],
                    f'нет заголовка или подвала Tab у {peer.name}')
            for color in (0xffabcdef, 0, 0x80ffff55):
                require(b'\x03\x00\x0cshadow_color' + color.to_bytes(4, 'big') in headers[0],
                        f'неверный цвет тени {color:08x} у {peer.name}')
            self.report['checks'].append(f'tab readback {peer.version}')
            # Ядро даёт цели сетевое имя, чтобы табло разных плагинов не пересекались.
            displays = packets('scoreboard_display_objective')
            require(len(displays) == 1 and displays[0][:1] == b'\x01', 'нет бокового табло')
            key = displays[0][1:]
            require(2 <= len(key) <= 17 and key[0] == len(key) - 1, 'неверное имя цели табло')
            require(any(p.startswith(key + b'\0') and b'JvmHeading' in p
                        for p in packets('scoreboard_objective')), 'нет заголовка цели табло')
            require(string('JvmLine') + key + varint(7) + b'\0\0' in packets('scoreboard_score'),
                    'нет строки с 7 очками у показанной цели')
            self.report['checks'].append(f'scoreboard {peer.version}')
        suggestions = [('s', ['slots4']), ('fail', []), ('many', ['many' + str(i) for i in range(100, 200)]),
                       ('bad', ['bad-good']), ('s', ['slots4'])]
        for index, (typed, values) in enumerate(suggestions):
            self.phase(f'jvm-tabs-{index}')
            prefix = '/jvmp '
            for peer in self.clients:
                peer.send('tab_complete', varint(3000 + index) + string(prefix + typed))
            self.pump(6, lambda: all(peer.suggestions() for peer in self.clients))
            for peer in self.clients:
                expected = (varint(3000 + index) + varint(len(prefix)) + varint(len(typed)) + varint(len(values))
                            + b''.join(string(v) + b'\0' for v in values))
                require(peer.suggestions() == [expected],
                        f'{peer.version} {typed} {peer.suggestions()!r} ожидалось {expected!r}')
                self.report['checks'].append(f'JVM suggestion {index} {peer.version}')
        self.phase('jvm-execute-as')
        self.console('execute as AliceTest run jvmp reply', 'jvm-reply-one', 'jvm-reply-two')
        self.pump(.2)
        require(not any(p.has('jvm-reply-') for p in self.clients), 'ответ ушёл исполнителю /execute as')
        for peer in self.clients:
            for test, marker in [('block', 'jvm-rejected'), ('private', 'jvm-formatted-' + peer.name),
                                 ('bukkit', 'jvm-picked'), ('open', 'jvm-shared')]:
                self.phase(f'jvm-chat-{test}-{peer.name}')
                peer.say('jvm-' + test)
                self.pump(6, lambda: peer.has(marker))
                self.check_chat()
                for receiver in self.clients:
                    payloads = [b for b in receiver.messages() if b'jvm-' in b]
                    expected = 1 if test == 'open' or receiver is peer else 0
                    require(len(payloads) == expected and all(marker.encode() in p for p in payloads),
                            f'неверная доставка {test} для {receiver.name}')
                    if test == 'private' and expected:
                        require(b'jvm-body' in payloads[0] and b'color\x00\x07#ffaa00' in payloads[0], 'потерян цвет текста')
                self.report['checks'].append(f'paper chat {test} {peer.version}')
            for skipped in ['login', 'Register', 'auth', 'changepassword', 'jvmp bad\ninput']:
                self.phase('jvm-skip-' + peer.name + '-' + skipped.split()[0])
                peer.command(skipped)
                self.check_chat()
            self.phase('jvm-cancel-command-' + peer.name)
            peer.command('jvmp blocked')
            self.pump(6, lambda: peer.has('jvm-prevented'))
            self.check_chat()
            require(not peer.has('Привет из JVM') and peer.has('Команду отменил плагин'),
                    'отменённая команда была выполнена')
            self.report['checks'].append(f'preprocess cancel and skip {peer.version}')
            self.phase('jvm-restricted-command-' + peer.name)
            peer.command('jvmp restricted')
            self.pump(6, lambda: peer.has('нет прав'))
            require(not peer.has('operator '), 'после замены команды игрок получил чужие права')
            self.report['checks'].append(f'preprocess permissions {peer.version}')
            self.phase('jvm-component-' + peer.name)
            peer.command('jvmp rewrite')
            self.pump(6, lambda: peer.has('jvm-reply-two'))
            replies = [packet for packet in peer.messages() if b'jvm-reply-' in packet]
            require(replies == [peer.message_bytes('jvm-reply-' + s) for s in ('one', 'two')],
                    f'порядок ответов {peer.name}')
            self.report['checks'].append(f'preprocess rewrite {peer.version}')
            for dimension, x in [('the_nether', 6.5), ('overworld', 7.5)]:
                self.phase(f'jvm-world-{peer.name}-{dimension}')
                self.command(f'execute in minecraft:{dimension} run tp {peer.name} {x} 100 2.5')
                self.pump(12, lambda: peer.position and peer.position[0] == x)
                self.report['checks'].append(f'world {dimension} {peer.version}')

        # Даже после исключения фильтра адресатов не должно быть общей рассылки.
        self.phase('jvm-filter-failure')
        self.clients[0].say('jvm-filter-failure')
        self.wait_log('Плагин jvmprobe упал:')
        self.console('plugman load jvmprobe', 'Загружен jvmprobe')
        self.console('jvmp toggle', 'Привет из JVM/Console/jvmprobe/jvmp/1/true')
        self.pump(.4)
        require(not any(p.has('jvm-filter-failure') for p in self.clients), 'сообщение утекло при сбое фильтра')
        self.report['checks'].append('private chat on listener failure')

    def mixed(self, work, args, port):
        self.console('plugman list', 'Загружено (11)', 'ordera 1.0 (JAR Bukkit,',
                     'orderb 1.0 (JAR Bukkit JVM,', 'hintsprobe 1.0 (JAR Bukkit JVM,',
                     'accessprobe 1.3 (JAR Bukkit JVM,', 'jarscheduled 1.0 (JAR Bukkit JVM,',
                     'valuesprobe 1.0 (JAR Bukkit,')
        for marker in ('before enable false', 'AccessProbe v1.3/AccessProbe/1.3/Visits/probe.AccessPlugin/true',
                       'bukkit delayed 0', 'sched ready true/false/false true/false/false false/false/true',
                       'sched done false/false/false false/false/true false/false/true false/true/true'):
            self.wait_log(marker)
        self.console('jaradmin', 'operator Console')
        self.console('ja rights', 'JarWelcome/O/true/true/true')
        self.console('jhi probe', 'console/Console/jhi/probe/5/1/0')
        for alias in ('locked', 'ld', 'vis', 'visits'):
            self.console(alias, 'нет прав')
        self.console('hx source', 'sender/true/false/false/true/true')
        self.command('forceload add 3 2')
        self.console('setblock 3 102 2 minecraft:command_block{Command:"hx source",auto:1b}',
                     '[@: sender/false/true/false/false/false]')
        self.command('setblock 3 102 2 air', 'forceload remove 3 2')
        self.console('say command-source-done', '[Server] command-source-done')
        reference = self.reference(args.jars)
        if args.schema774:
            tables = {774: schema(args.schema774, 774), 777: schema(args.schema777, 777)}
            # Те же точные ответы, порядок обработчиков, отмена и повторная загрузка, что в Rust.
            self.network(port, tables, args.first, work, None, reference, self.verify_clients)


def run(args, mode, port):
    require(26000 <= port < 30000, 'нужен отдельный тестовый порт')
    with socket.socket() as test:
        test.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        test.bind(('127.0.0.1', port))
    out = args.output / mode
    out.mkdir(parents=True)
    report = dict(mode=mode, checks=[], commands=[], rows=[], jars={}, sha256=digest(args.binary))
    with tempfile.TemporaryDirectory(prefix='mcsa-launcher-') as name:
        work = Path(name)
        for folder in ('config', 'plugins', 'mods', 'empty-path'):
            (work / folder).mkdir()
        binary = work / 'mcsheriffanya'
        server_jar = work / 'server.jar'
        enabled = mode in ('mixed', 'all')
        native = mode == 'no-launcher'
        if native or not args.bundled:
            shutil.copyfile(args.binary, binary)
            binary.chmod(0o700)
        if not native:
            shutil.copyfile(args.launcher, server_jar)
        sources = {'plugins/' + PROBE: args.probe, 'plugins/welcome-1.0.jar': args.jars / 'bukkit.jar',
                   'mods/tunnels.jar': args.jars / 'fabric.jar'}
        if mode == 'mixed':
            for folder, jars in [('plugins', ('access', 'scheduled', 'hints', 'order-a', 'order-b', 'values')),
                                 ('mods', ('named', 'modinfo'))]:
                for jar in jars:
                    sources[f'{folder}/{jar}.jar'] = args.jars / f'{jar}.jar'
        for dest, source in sources.items():
            shutil.copyfile(source, work / dest)
            report['jars'][dest] = digest(source)

        env = configure(work, port, legacy=True, disabled=mode == 'disabled')
        if mode != 'default':
            selected = {'mixed': ', '.join(SELECTED), 'wrong-name': 'other.jar'}.get(mode, '*')
            with (work / 'config/mcsa.properties').open('a', encoding='utf-8') as config:
                config.write('jvm-plugins=' + selected + '\n')
        # Пустой PATH даже в режиме JVM. Плагину доступна только Java лаунчера.
        panel = mode == 'mixed'
        panel_args = [f'-Dspt={port}'] if panel else []
        cmd = [binary] if native else [args.java, '-Xms16m', '-Xmx224m', '-XX:ActiveProcessorCount=2',
                                      *panel_args, '-jar', server_jar, 'nogui']
        env.pop('SERVER_PORT', None)
        env.pop('MCSA_PANEL_READY', None)
        env['MCSA_AUTO_UPDATE'] = '0'
        log = out / 'server.log'
        path = work / 'plugins/JvmProbe/state.txt'
        with log.open('wb') as stream:
            server = subprocess.Popen(cmd, cwd=work, stdin=subprocess.PIPE, stdout=stream, stderr=subprocess.STDOUT,
                                      text=True, env=env, start_new_session=True)
        session = JvmCheck(server, report, log)
        report['pid'] = server.pid
        try:
            session.wait_log('Готово (', timeout=120)
            require(digest(binary) == report['sha256'], 'ядро не совпало со сборкой')
            if enabled:
                session.trusted(path)
                if mode == 'mixed':
                    session.mixed(work, args, port)
                    session.reload_probe(path, bool(args.schema774))
            elif mode == 'disabled':
                session.console('plugman list', 'Загружено (0)')
            elif native:
                session.wait_log('для jvm-plugins запусти совместимый server.jar')
                session.console('plugman list', 'Загружено (1)', 'tunnels 1.0 (JAR Fabric,')
            else:
                session.console('plugman list', 'jarwelcome 1.0 (JAR Bukkit,', 'tunnels 1.0 (JAR Fabric,')
                session.console('ja rights', 'JarWelcome/O/true/true/true')
            if enabled:
                path.with_name('read-on-disable').touch()
            previous = state(path)
            require(bool(previous) == enabled, 'незапрошенный запуск Java-плагина')
        finally:
            for peer in session.clients:
                peer.sock.close()
            report['stop'] = stop_server(server)
            report['exit'] = server.returncode
            report['lifecycle'] = state(path)
            (out / 'result.json').write_text(json.dumps(report, ensure_ascii=False), encoding='utf-8')
        require(report['stop'] == 'stop-and-stdin-eof' and not report['exit'], 'некорректная остановка')
        require(state(path) == previous + ([f'disabled-world-read {server.pid}', f'disable {server.pid}'] if enabled else []), 'ошибка при остановке')
        require(all(digest(work / dest) == h for dest, h in report['jars'].items()), 'входной JAR изменился')
        text = log.read_text(encoding='utf-8')
        require(text.count('Done (') == int(panel), 'неверное число сигналов готовности панели')
        if panel:
            require(text.index('Готово (') < text.index('Done ('), 'преждевременный сигнал панели')
        if mode in ('disabled', 'default', 'no-launcher'):
            require('Включены доверенные плагины JVM' not in text, 'незапрошенный мост JVM')
        for marker in ('panicked at', 'probe-private-example', 'sched unexpected', 'unexpected task',
                       'unexpected completion side effect', 'order fault leaked', 'order budget leaked'):
            require(marker not in text, f'лишнее действие {marker}')
        print(mode, len(report['checks']), 'проверок, чистая остановка', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('binary', 'launcher', 'probe', 'jars', 'output', 'java'):
        parser.add_argument('--' + key, required=True, type=lambda s: Path(s).resolve())
    parser.add_argument('--schema774', type=Path)
    parser.add_argument('--schema777', type=Path)
    parser.add_argument('--first', type=int, choices=(774, 777), default=774)
    parser.add_argument('--port', type=int, required=True)
    parser.add_argument('--bundled', action='store_true')
    parser.add_argument('--modes', nargs='+', choices=MODES, default=MODES)
    args = parser.parse_args()
    require(bool(args.schema774) == bool(args.schema777), 'нужны обе схемы протокола')
    require(args.java.is_file() and os.access(args.java, os.X_OK), 'укажите java из JDK 17+')
    for i, mode in enumerate(args.modes):
        run(args, mode, args.port + i)


if __name__ == '__main__':
    main()
