#!/usr/bin/env python3
"""Версия сервера, права и пакеты F3+F4 до и после op/deop. Только временный сервер."""
import argparse
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'jar-runtime'))
from check_server import Check, Player, configure, connect, require, schema, stop_server


class Client(Player):
    def __init__(self, *args):
        super().__init__(*args)
        self.access = []
        self.modes = []

    def observe_packet(self, name, payload):
        if name == 'entity_status':
            entity, status = struct.unpack('>iB', payload)
            if 24 <= status <= 28:
                require(entity == self.id, f'{self.version} получил права чужой сущности')
                self.access.append(status - 24)
        if name == 'declare_commands':
            self.access.append('tree')
        if name == 'game_state_change' and payload[0] == 3:
            self.modes.append(struct.unpack('>f', payload[1:])[0])
        super().observe_packet(name, payload)


def check_session(binary, work, env, port, schemas, returning):
    log = work / 'console.log'
    with log.open('w') as stream:
        server = subprocess.Popen([binary], cwd=work, env=env, stdin=subprocess.PIPE, stdout=stream,
                                  stderr=subprocess.STDOUT, text=True, start_new_session=True)
    session = Check(server, dict(checks=[], commands=[], rows=[]), log)
    try:
        session.wait_log('Готово (', timeout=90)
        session.console('version', 'id = 26.3', 'data = 5023', 'protocol = 777 (0x309)',
                        'pack_resource = 97.1', 'pack_data = 121.0')
        for version, nick in ((774, 'AliceTest'), (777, 'BobTest')):
            def factory(sock, table, name=nick, v=version):
                return Client(sock, table, name, v, session.report['rows'])
            peer = connect(port, schemas[version], factory, version=version, username=nick,
                           login_uuid=bytes([version % 256, len(nick)]) * 8)
            session.clients.append(peer)
            session.pump(15, lambda: peer.position and 'tree' in peer.access)
        session.check_chat()
        initial, target = (4, 0) if returning else (0, 4)
        command = 'deop' if returning else 'op'
        for peer in session.clients:
            require(peer.access == [initial, 'tree'], f'{peer.version} вход: {peer.access}')
        for peer in session.clients:
            session.phase(f'{command}-{peer.name}')
            session.command(f'{command} {peer.name}')
            session.pump(6, lambda: peer.access.count('tree') >= 2)
            require(peer.access == [initial, 'tree', target, 'tree'], f'{peer.version} {command}: {peer.access}')
            if returning:
                peer.command('gamemode creative')
                session.pump(6, lambda: peer.has('нет прав'))
                require(not peer.modes, 'игрок без прав сменил режим')
                session.phase(f'switch-denied-{peer.version}')
                peer.send('change_gamemode', bytes([1]))
                session.pump(6, lambda: peer.has('нет прав'))
                require(not peer.modes, 'переключатель обошёл снятие прав')
            else:
                # У сервера один профиль для обоих клиентов, даже когда
                # ответ в списке серверов учитывает версию входящего клиента.
                session.phase(f'version-{peer.version}')
                peer.command('version')
                session.pump(6, lambda: peer.has('commands.version.stable.yes', 'system_chat'))
                fields = {'id': b'26.3', 'data': struct.pack('>i', 5023),
                          'protocol': struct.pack('>i', 777), 'pack.resource': b'97.1', 'pack.data': b'121.0'}
                for key, value in fields.items():
                    label = f'commands.version.{key}'.encode()
                    require(any(label in msg and value in msg for msg in peer.messages()),
                            f'{peer.version} неверное поле версии сервера: {key}')
                session.phase(f'gamemode-{peer.version}')
                peer.command('gamemode survival')
                session.pump(6, lambda: peer.modes == [0.0])
                # F3+F4 отправляет отдельный пакет. Повтор того же режима
                # не должен присылать ещё одно событие смены режима.
                expected = [0.0]
                for mode in (1, 3, 3, 2, 0):
                    session.phase(f'switch-{peer.version}-{mode}-{len(expected)}')
                    peer.send('change_gamemode', bytes([mode]))
                    if expected[-1] != mode:
                        expected.append(float(mode))
                        session.pump(6, lambda: peer.modes == expected)
                session.check_chat()
                require(peer.modes == expected, f'{peer.version} события F3+F4: {peer.modes}')
        session.check_chat()
        for peer in session.clients:
            require(peer.modes == ([] if returning else [0.0, 1.0, 3.0, 2.0, 0.0]),
                    f'{peer.version} неверная смена своего или чужого режима: {peer.modes}')
            require(peer.access == [initial, 'tree', target, 'tree'], f'лишняя рассылка: {peer.access}')
            print(f'{peer.version} {command}: {peer.access}, режим проверен', flush=True)
    finally:
        for peer in session.clients:
            peer.sock.close()
        reason = stop_server(server)
    require(reason == 'stop-and-stdin-eof' and server.returncode == 0, 'остановка сервера')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', required=True, type=Path)
    parser.add_argument('--port', required=True, type=int)
    parser.add_argument('--schema774', required=True, type=Path)
    parser.add_argument('--schema777', required=True, type=Path)
    args = parser.parse_args()
    schemas = {774: schema(args.schema774, 774), 777: schema(args.schema777, 777)}
    with tempfile.TemporaryDirectory(prefix='mcsa-op-') as name:
        work = Path(name)
        for folder in ('config', 'plugins', 'mods', 'empty-path'):
            (work / folder).mkdir()
        # Перезапуск отличает повторную рассылку при op от чтения уже готового ops.json.
        for returning in (False, True):
            port = args.port + int(returning)
            env = configure(work, port)
            check_session(args.binary.resolve(), work, env, port, schemas, returning)


if __name__ == '__main__':
    main()
