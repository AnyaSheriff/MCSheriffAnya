#!/usr/bin/env python3
"""Приёмка на временном сервере без Java, с необязательной парой сетевых клиентов."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'tools' / 'protocol-bridge'))
from probe_shared_survival import Peer, Session, connect, packed, require, schema, stop_server, string, varint


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


CHAT_PACKETS = ('system_chat', 'profileless_chat', 'disguised_chat', 'player_chat')


class Player(Peer):
    def observe_packet(self, name, payload):
        if name in CHAT_PACKETS or name in ('declare_commands', 'tab_complete', 'scoreboard_objective',
                                            'scoreboard_display_objective', 'scoreboard_score', 'playerlist_header'):
            self.rows.append(dict(peer=self.name, version=self.version, phase=self.phase,
                                  packet=name, hex=payload.hex()))
        super().observe_packet(name, payload)

    def has(self, text, packet=None):
        return any(row['peer'] == self.name and row['phase'] == self.phase
                   and row.get('packet') and (not packet or row['packet'] == packet)
                   and text.encode() in bytes.fromhex(row['hex']) for row in self.rows)

    @staticmethod
    def message_bytes(text):
        # Строка NBT передаётся в Modified UTF-8. У символов вне BMP в ней
        # два кодовых элемента UTF-16, каждый занимает по три байта.
        encoded = b''.join(chr(unit).encode('utf-8', 'surrogatepass') if unit else b'\xc0\x80'
                           for (unit,) in struct.iter_unpack('>H', text.encode('utf-16-be')))
        return b'\x08' + struct.pack('>H', len(encoded)) + encoded + b'\0'

    def plain_message(self, text):
        expected = self.message_bytes(text)
        return any(row['peer'] == self.name and row['phase'] == self.phase
                   and row.get('packet') == 'system_chat' and bytes.fromhex(row['hex']) == expected
                   for row in self.rows)

    def messages(self):
        return [bytes.fromhex(r['hex']) for r in self.rows if r['peer'] == self.name
                and r['phase'] == self.phase and r.get('packet') == 'system_chat']

    def tree(self, visits):
        trees = [bytes.fromhex(r['hex']) for r in self.rows if r['peer'] == self.name
                 and r.get('packet') == 'declare_commands' and r['phase'] == self.phase]
        if not trees:
            return False
        data = trees[-1]
        return (all(string(k) in data for k in ('tunnels', 'jarhi', 'hx', 'hints', 'hintplain'))
                and all((string(k) in data) == visits for k in ('visits', 'vis'))
                and all(string(k) not in data for k in ('locked', 'ld', 'jaradmin', 'hxo', 'hintop')))

    def suggestions(self):
        return [bytes.fromhex(r['hex']) for r in self.rows if r['peer'] == self.name
                and r.get('packet') == 'tab_complete' and r['phase'] == self.phase]

    def say(self, text):
        self.send('chat_message', string(text) + struct.pack('>qq', int(time.time()*1000), 0) + bytes(6))

    def command(self, text):
        self.send('chat_command', string(text))

    def mine(self, pos):
        self.sequence += 1
        self.send('block_dig', b'\x00' + packed(*pos) + b'\x01' + varint(self.sequence))

    def states(self, start, pos):
        return [r['state'] for r in self.records[start:] if r['name'] == 'block_change'
                and r['position'] == list(pos)]


class Check(Session):
    def __init__(self, server, report, log):
        super().__init__(server, report)
        self.log = log

    def wait_log(self, text, offset=0, timeout=10):
        end = time.monotonic() + timeout
        while text not in self.log.read_text(errors='replace')[offset:]:
            require(self.server.poll() is None, 'ядро уже завершилось')
            if time.monotonic() > end:
                raise TimeoutError(f'в журнале нет {text!r}')
            if self.clients:
                self.pump(.06)
            else:
                time.sleep(.04)
        self.report['checks'].append(text)

    def console(self, command, *checks):
        start = len(self.log.read_text(errors='replace'))
        self.command(command)
        for text in checks:
            self.wait_log(text, start)

    def completions(self):
        # Номер запроса, диапазон замены в UTF-16, варианты и отсутствие
        # дополнительных пояснений проверяем по полному ответу каждого клиента.
        cases = [
            ('/hx a', ['amber', 'azure']), ('/hints с', ['синий']),
            ('/Hx fallback', ['plugin-Hx']),
            ('/hx ', ['amber', 'azure', 'синий']), ('/hx empty', []),
            ('/hintlambda ', ['lambda-hintlambda']), ('/hintexec ', ['exec-hintexec']),
            ('/hintplain Al', ['AliceTest']), ('/hintreset ', ['plugin-hintreset']),
            ('/hintplain al', ['AliceTest']),
            ('/hints 😀', []),
        ]
        for i, (line, values) in enumerate(cases, 1):
            typed = line.rsplit(' ', 1)[1]
            length = len(typed.encode('utf-16-le')) // 2
            start = len(line.encode('utf-16-le')) // 2 - length
            self.phase(f'suggest-{i}')
            for peer in self.clients:
                peer.send('tab_complete', varint(peer.version + i) + string(line))
            self.pump(6, lambda: all(c.suggestions() for c in self.clients))
            for peer in self.clients:
                expected = (varint(peer.version + i) + varint(start) + varint(length) + varint(len(values))
                            + b''.join(string(v) + b'\0' for v in values))
                require(peer.suggestions() == [expected],
                        f'{peer.version} {line!r} {peer.suggestions()!r} ожидалось {expected!r}')
                self.report['checks'].append(f'suggestions {peer.version} {line!r}')

    def priority(self, kind, start, cancelled):
        state = str(cancelled).lower()
        self.wait_log(f'order {kind} A monitor {state}', start)
        expected = ['A lowest true', 'B high true']
        if not cancelled:
            expected.append('A highest false')
        expected.append(f'A monitor {state}')
        marker = f'order {kind} '
        actual = [line.partition(marker)[2].strip() for line in
                  self.log.read_text(errors='replace')[start:].splitlines() if marker in line]
        require(actual == expected, f'{kind} порядок и отмена: {actual} вместо {expected}')
        self.report['checks'].append(f'priority {kind} {state}')

    def mixed_veto(self, work, wasm):
        # При запрете WASM ни один JAR не может разрешить разрушение заново.
        # Тот же блок после выгрузки защиты проходит всю цепочку обработчиков.
        folder = work/'plugins/protect-spawn'
        folder.mkdir()
        shutil.copyfile(wasm, folder/'protect-spawn.wasm')
        (folder/'plugin.toml').write_text('name = "protect-spawn"\nversion = "0.1.0"\napi = "0.1"\n')
        self.report['wasm_sha256'] = digest(wasm)
        self.console('plugman load protect-spawn', 'protect-spawn: радиус 16')
        pos = (1, 100, 2)
        self.phase('wasm-protected')
        before = [len(c.records) for c in self.clients]
        self.command('setblock 1 100 2 stone')
        self.pump(5, lambda: all(c.states(n, pos) and c.states(n, pos)[-1] != 0
                                 for c, n in zip(self.clients, before)))
        original = [c.states(n, pos)[-1] for c, n in zip(self.clients, before)]
        for peer in self.clients:
            self.phase(f'wasm-protected-{peer.version}')
            offsets = [len(c.records) for c in self.clients]
            start = len(self.log.read_text(errors='replace'))
            peer.mine(pos)
            self.wait_log('fabric canceled 1/100/2', start)
            marker = f'WASM_PRESERVED_{peer.version}'
            self.command('execute if block 1 100 2 stone run say ' + marker)
            self.pump(5, lambda: all(c.has(marker) for c in self.clients))
            for c, offset, expected in zip(self.clients, offsets, original):
                states = c.states(offset, pos)
                require((states or c != peer) and all(s == expected for s in states), 'обход защиты WASM')
                require(c.has('точка появления под защитой') == (c == peer), 'получатель предупреждения WASM')
            log = self.log.read_text(errors='replace')[start:]
            require(log.count('fabric canceled ') == log.count('named canceled') == 1
                    and not any(s in log for s in ('order block ', 'bukkit break ', 'fabric before ',
                                                    'named before', 'named after')), 'запрет WASM обработан дважды')
            self.report['checks'].append(f'wasm veto {peer.version}')
        self.console('plugman unload protect-spawn', 'protect-spawn выгружен')
        self.phase('wasm-released')
        offsets = [len(c.records) for c in self.clients]
        start = len(self.log.read_text(errors='replace'))
        self.clients[0].mine(pos)
        self.wait_log('named after', start)
        self.priority('block', start, False)
        self.command('execute if block 1 100 2 air run say WASM_RELEASED')
        self.pump(5, lambda: all(c.has('WASM_RELEASED') for c in self.clients))
        require(all(c.states(n, pos) and c.states(n, pos)[-1] == 0 for c, n in zip(self.clients, offsets)),
                'после выгрузки WASM блок остался')
        self.report['checks'].append('both players see removal after unloading WASM')

    def ordering_failures(self):
        peer, other = self.clients
        # У перезагруженного плагина новая регистрация в том же приоритете.
        for expected in ('AB', 'BA'):
            self.phase('tie-' + expected)
            if expected == 'BA':
                self.console('plugman reload ordera', 'перезагружен ordera')
            start = len(self.log.read_text(errors='replace'))
            peer.say('order-tie')
            self.wait_log('order tie ' + expected[-1], start)
            lines = self.log.read_text(errors='replace')[start:].splitlines()
            got = [s.partition('order tie ')[2].strip() for s in lines if 'order tie ' in s]
            require(got == list(expected), f'порядок регистрации {got}')
            self.report['checks'].append('registration ' + expected)
        for kind in ('chat', 'budget', 'block'):
            self.phase('fault-' + kind)
            start = len(self.log.read_text(errors='replace'))
            if kind == 'block':
                pos = (3, 100, 2)
                before = [len(c.records) for c in self.clients]
                self.command('setblock 3 100 2 stone')
                self.pump(5, lambda: all(c.states(n, pos) and c.states(n, pos)[-1] != 0
                                          for c, n in zip(self.clients, before)))
                original = peer.states(before[0], pos)[-1]
                offset = len(peer.records)
                peer.mine(pos)
                self.wait_log('fabric canceled 3/100/2', start)
                self.command('execute if block 3 100 2 stone run say JAR_FAULT_PRESERVED')
                self.pump(5, lambda: all(c.has('JAR_FAULT_PRESERVED') for c in self.clients))
                require(peer.states(offset, pos) and all(s == original for s in peer.states(offset, pos)),
                        'ошибка обработчика вернула сломанный блок на сервере, но не у клиента')
            else:
                peer.say('order-budget' if kind == 'budget' else 'order-fault')
            if kind == 'budget':
                self.wait_log('order budget saved', start)
                self.wait_log('слишком много сообщений', start)
            else:
                self.wait_log(f'order fault {kind} A committed', start)
                self.wait_log(f'order fault {kind} B observed true', start)
                self.wait_log('деление на нуль', start)
                self.pump(5, lambda: peer.plain_message(f'order fault {kind} saved'))
                require(not other.has('order fault'), 'личный ответ ушёл постороннему')
            self.wait_log('Плагин ordera упал', start)
            self.check_chat()
            for text in ('order-fault', 'order-budget', 'committed-', 'discard-', 'order fault leaked'):
                require(not any(c.has(text) for c in self.clients), f'в чат ушло {text}')
            log = self.log.read_text(errors='replace')[start:]
            require(log.count('Плагин ordera упал') == 1, 'обработчик продолжил работу после ошибки')
            self.console('plugman load ordera', 'Загружен ordera')
            self.report['checks'].append('fault isolated ' + kind)

    def mining(self):
        self.phase('mining')
        self.command('fill -4 99 -4 4 99 4 stone', 'fill -4 100 -4 4 104 4 air',
                     'tp AliceTest 0.5 100 0.5 0 0', 'tp BobTest 0.5 100 -0.5 0 0')
        self.pump(6, lambda: all(c.position[1] == 100 for c in self.clients))
        self.check_chat()
        attempts = 0
        cancelled = 0
        for peer in self.clients:
            for block, pos, deny in [('stone', (0,100,2), None),
                                     ('gold_block', (2,100,1), 'Bukkit'),
                                     ('iron_block', (1,100,2), None),
                                     ('cobblestone', (-1,100,2), 'OrderA'),
                                     ('chest', (-2,100,1), 'Fabric')]:
                self.phase(f'mine-{peer.version}-{block}')
                at = ' '.join(map(str,pos))
                xyz = '/'.join(map(str,pos))
                self.command(f'setblock {at} air')
                self.check_chat()
                before = [len(c.records) for c in self.clients]
                self.command(f'setblock {at} {block}')
                self.pump(5, lambda: all(c.states(n,pos) and c.states(n,pos)[-1] != 0
                                          for c,n in zip(self.clients,before)))
                original = [c.states(n,pos)[-1] for c,n in zip(self.clients,before)]
                offsets = [len(c.records) for c in self.clients]
                log_start = len(self.log.read_text(errors='replace'))
                peer.mine(pos)
                attempts += 1
                self.wait_log(f'fabric before {xyz}/{str(block == "chest").lower()}',log_start)
                self.wait_log('named canceled' if deny else 'named after', log_start)
                ordered = pos[2] == 2 and pos[0] != 0
                if ordered:
                    self.priority('block', log_start, bool(deny))
                if deny != 'Fabric':
                    # Лог WelcomePlugin в NORMAL предшествует возможной отмене запрета в HIGH.
                    state = str(ordered or bool(deny)).lower()
                    self.wait_log(f'bukkit break {peer.name}/{block.upper()}/{xyz}/{state}', log_start)
                if deny:
                    cancelled += 1
                    self.wait_log(f'fabric canceled {xyz}',log_start)
                if deny == 'Bukkit':
                    self.pump(5, lambda: peer.has('Bukkit отменил добычу GOLD_BLOCK'))
                    require(not any(c.has('Bukkit отменил') for c in self.clients if c != peer), 'личное предупреждение')
                marker = f'JAR_WORLD_{peer.version}_{block}'
                self.command(f'execute if block {at} {block if deny else "air"} run say {marker}')
                self.pump(5, lambda: all(c.has(marker) for c in self.clients))
                for c,start,prior in zip(self.clients,offsets,original):
                    states = c.states(start,pos)
                    if deny:
                        require((states or c != peer) and all(s == prior for s in states), f'{c.name} откат {states}')
                    else:
                        require(states and states[-1] == 0, f'{c.name} блок остался {states}')
                log = self.log.read_text(errors='replace')[log_start:]
                require(log.count('fabric before ')==1 and log.count('fabric canceled ')==int(bool(deny))
                        and log.count('bukkit break ')==int(deny!='Fabric'), f'порядок обработчиков {block}')
                require(log.count('named before') == 1 and log.count('named after') == int(not deny)
                        and log.count('named canceled') == int(bool(deny))
                        and log.index('named before') < log.index('named canceled' if deny else 'named after'),
                        f'событие результата разрушения {block}')
                self.report['checks'].append(f'{peer.version} {block} {deny or "allow"} both players and world')
            peer.command('tunnels')
            expected = f'tunnels/{peer.name}/2 attempts={attempts} cancelled={cancelled}'
            self.pump(5, lambda: peer.has(expected))
            self.report['checks'].append(expected)

    def reference(self, jars):
        source = jars/'values.tsv'
        rows = [line.split('\t', 1) for line in source.read_text(encoding='utf-8').splitlines()]
        require(len(rows) == 256 and all(len(row) == 2 and row[0] == str(i) for i, row in enumerate(rows)),
                'повреждён эталон Java')
        expected = [row[1] for row in rows]
        self.report['reference_sha256'] = digest(source)
        # Один сеанс плагина, по 16 запросов с границей в журнале. Повторяющиеся
        # строки должны оставаться на своих местах.
        for start in range(0, len(rows), 16):
            marker = f'values-done-{start}'
            before = len(self.log.read_text(encoding='utf-8'))
            self.command(*(f'valprobe {i}' for i in range(start, start+16)), 'say ' + marker)
            self.wait_log(marker, before)
            lines = self.log.read_text(encoding='utf-8')[before:].splitlines()
            got = [line.partition(']: ')[2] for line in lines if ']: ' in line]
            require(len(got) >= 17 and got[:16] == expected[start:start+16] and got[16] == '[Server] ' + marker,
                    f'ответы консоли расходятся с Java с группы {start}')
        self.report['checks'].append('256 Java answers on console')
        return expected

    def private_replies(self, peer, other, reference):
        begin = len(peer.rows)
        sender = 'sender/false/false/true/true/false'
        self.phase(f'sender-{peer.version}')
        peer.command('hx source')
        self.pump(6, lambda: peer.plain_message(sender))
        # Каждой строке sendMessage(String...) соответствует отдельный пакет.
        # Сначала пустой массив, далее псевдоним в исходном регистре и аргументы.
        self.phase(f'batch-{peer.version}')
        peer.command('Hx batch строка 🚀')
        self.pump(6, lambda: peer.plain_message('🚀'))
        expected = ['hints', 'hx', 'Hx', 'batch', 'строка', '🚀']
        require(peer.messages() == list(map(peer.message_bytes, expected)) and not other.messages(),
                f'неверный адресат, порядок или содержимое sendMessage для {peer.version}')
        self.report['checks'].append(f'batch {peer.version}')
        for start in range(0, len(reference), 16):
            self.phase(f'values-{peer.version}-{start}')
            for i in range(start, start+16):
                peer.command(f'valprobe {i}')
            self.pump(8, lambda: len(peer.messages()) >= 16)
            want = list(map(peer.message_bytes, reference[start:start+16]))
            require(peer.messages() == want and not other.messages(),
                    f'ответы {peer.version} расходятся с Java с группы {start}')
        # После последней группы отправляем контрольное сообщение в оба сокета.
        # Дубликат или чужой ответ мог задержаться до смены фазы на клиенте.
        self.phase(f'private-end-{peer.version}')
        self.check_chat()
        marker = f'survival-check-{self.check_id:06}'.encode()
        for target in (peer, other):
            payloads = [bytes.fromhex(r['hex']) for r in target.rows[begin:]
                        if r['peer'] == target.name and r.get('packet') in CHAT_PACKETS]
            wanted = [sender, *expected, *reference] if target is peer else []
            require(payloads and marker in payloads[-1]
                    and payloads[:-1] == list(map(peer.message_bytes, wanted)),
                    f'потерянный, лишний или чужой ответ у {target.name} для {peer.version}')
        self.report['checks'].append(f'private sender and ordered replies {peer.version}')
        self.report['checks'].append(f'256 private Java answers for {peer.version}')

    def network(self, port, schemas, first, work, wasm, reference, before_disconnect=None):
        for i, (version, nick) in enumerate(zip((first, 1551-first), ('AliceTest', 'BobTest')), 1):
            def factory(sock, table, username=nick, v=version):
                return Player(sock, table, username, v, self.report['rows'])
            peer = connect(port, schemas[version], factory, version=version, username=nick,
                           login_uuid=bytes([version % 256, len(nick)]) * 8)
            self.clients.append(peer)
            self.pump(15, lambda: peer.position and peer.has(f'Добро пожаловать, {nick} ✨ {i}'))
            self.wait_log(f'fabric join {i}')
            self.pump(6, lambda: peer.tree(True))
            self.report['checks'].append(f'join {version}')
        self.check_chat()
        self.wait_log('mods query/3/true/true/true/false/false')
        self.wait_log('mods iter/3/1/1/6')
        self.wait_log('mods peer/tunnels/1.0')
        self.completions()
        for i, peer in enumerate(self.clients, 1):
            # Полученный ответ сверяется по байтам сообщения именно этого игрока.
            self.phase(f'command-{i}')
            peer.command('ja hello abc')
            expected = f'player/{peer.name}/ja/hello/8/{i+1}/2'
            self.pump(6, lambda: peer.has(expected))
            require(not self.clients[i % 2].has(expected), 'личный ответ ушёл постороннему')
            self.report['checks'].append(expected)
            self.phase(f'many-{i}')
            peer.command('ja many')
            self.pump(8, lambda: peer.has('part/35/'))
            messages = [bytes.fromhex(r['hex']) for r in peer.rows if r['peer'] == peer.name and
                        r['phase'] == peer.phase and r.get('packet') == 'system_chat' and
                        b'part/' in bytes.fromhex(r['hex'])]
            expected_parts = [('part/' + str(n) + '/' + 'abcd' * 512 + '/end').encode() for n in range(36)]
            require(messages == [b'\x08' + struct.pack('>H', len(s)) + s + b'\x00' for s in expected_parts],
                    f'несколько ответов потеряны или перемешаны, получено {len(messages)}')
            require(not self.clients[i % 2].has('part/'), 'длинный ответ ушёл постороннему')
            self.report['checks'].append(f'36 messages over 64 KiB for {peer.version}')
            self.private_replies(peer, self.clients[i % 2], reference)
            self.phase(f'rights-{i}')
            peer.command('ja rights')
            self.pump(6, lambda: peer.has('JarWelcome/P/false/true/false'))
            self.report['checks'].append(f'rights {peer.version}')
            for n, label in enumerate(('vis', 'visits'), 1):
                self.phase(f'visits-{i}-{label}')
                peer.command(label + ' details')
                counter = f'visits/{label}/{peer.name}/{n}/vis/{i}/{i}/true/true/false'
                self.pump(6, lambda: peer.plain_message(counter) and peer.plain_message('Counter /<command> 255 🚀'))
                require(not self.clients[i % 2].has(counter), 'личная статистика видна другому игроку')
                self.report['checks'].append(counter)
            for label in ('locked', 'ld'):
                self.phase(f'locked-{i}-{label}')
                peer.command(label)
                self.pump(6, lambda: peer.has('нет прав'))
                self.report['checks'].append(f'denied {peer.version} {label}')
            self.phase(f'gc-{i}')
            peer.command('ja gc')
            self.pump(6, lambda: peer.has(f'gc/{i}'))
            self.report['checks'].append(f'gc {peer.version}')
            self.phase(f'fabric-{i}')
            peer.command('tunnels')
            expected = f'tunnels/{peer.name}/2'
            self.pump(6, lambda: peer.has(expected))
            self.report['checks'].append(expected)
            self.phase(f'denied-{i}')
            peer.command('jaradmin')
            self.pump(6, lambda: peer.has('нет прав'))
            require(not peer.has('operator '), 'команда оператора доступна без прав')
            self.report['checks'].append(f'denied {peer.version}')
            self.phase(f'chat-{i}')
            peer.say(f'hi test{i}')
            self.pump(6, lambda: all(c.has(f'[JAR] hi test{i}') for c in self.clients))
            self.report['checks'].append(f'chat {peer.version}')
            self.phase(f'cancel-{i}')
            peer.say('hide-me')
            peer.command('tunnels')
            self.pump(6, lambda: peer.has(expected))
            self.check_chat()
            require(not any(c.has('hide-me') for c in self.clients), 'отменённое сообщение дошло')
            self.report['checks'].append(f'cancel {peer.version}')
            for token in ('pass', 'stop'):
                self.phase(f'priority-{i}-{token}')
                start = len(self.log.read_text(errors='replace'))
                peer.say('order-' + token)
                self.priority('chat', start, token == 'stop')
                if token == 'pass':
                    self.pump(6, lambda: all(c.has('marked-pass') for c in self.clients))
                else:
                    peer.command('Hx')
                    self.pump(6, lambda: peer.plain_message('ran-Hx'))
                    self.check_chat()
                    require(not any(c.has('marked-stop') for c in self.clients), 'отмена второго плагина потерялась')
                require(not any(c.has('order-' + token) for c in self.clients), 'ушёл старый текст')
                self.report['checks'].append(f'{peer.version} priority {token}')
        self.mining()
        if wasm:
            self.mixed_veto(work, wasm)
        self.ordering_failures()
        # У execute as меняется имя исполнителя, права задаёт источник цепочки.
        self.console('execute as AliceTest run jaradmin', 'operator AliceTest')
        self.console('execute as BobTest run ja rights', 'JarWelcome/O/true/true/true')
        self.console('execute as AliceTest run vis', 'нет прав')
        for enabled, action, result in [(False, 'unload', 'accessprobe выгружен'),
                                        (True, 'load', 'Загружен accessprobe')]:
            self.phase('tree-' + action)
            self.console('plugman ' + action + ' accessprobe', result)
            self.pump(6, lambda: all(c.tree(enabled) for c in self.clients))
            self.report['checks'].append('both command trees ' + action)
        self.phase('visits-reset')
        self.clients[0].command('vis')
        self.pump(6, lambda: self.clients[0].plain_message('visits/vis/AliceTest/1/vis/1/1/true/true/false'))
        self.report['checks'].append('isolated reload reset')
        if before_disconnect is not None:
            before_disconnect()
        while self.clients:
            peer = self.clients.pop()
            peer.sock.close()
            self.wait_log(f'bukkit quit {peer.name}')
            self.wait_log(f'fabric quit {len(self.clients)}')

    def test(self, work, jars, port, schemas, first, wasm):
        self.wait_log('Готово (', timeout=120)
        self.wait_log('bukkit enabled')
        self.wait_log('fabric started')
        self.wait_log('mods self/modinfo/Mod Info/2.3.4-test/Пример мода')
        text = self.log.read_text(errors='replace')
        common = max(text.index(s) for s in ('mods iter/7/1/1/6', 'named main', 'fabric main'))
        server = [text.index(s) for s in ('named server', 'fabric server')]
        require(common < min(server) and max(server) < text.index('named commands') < text.index('named starting')
                < text.index('Подготовка мира "') < text.rindex('Подготовка мира "')
                < min(text.index(s) for s in ('named started', 'fabric started')),
                'нарушен порядок общих и серверных точек входа или открытия измерений')
        self.report['checks'].append('all main, all server, commands, starting, worlds, started')
        # Два мода заявили одну команду. Ещё один пытается занять её в onStart.
        # Ошибка первого владельца при запуске должна освободить место второму.
        for marker in ('startup late armed', 'startup alpha commands', 'startup beta commands',
                       'aa_late.jar — команда «startupcheck» уже занята', 'alpha_fault.jar — деление на нуль',
                       'startup beta started', 'startup peers/false/true'):
            self.wait_log(marker)
        self.console('startupcheck', 'startupcheck/beta_healthy')
        self.console('plugman list', 'Загружено (13)', 'beta_healthy', 'observer_peer')
        for name in ('observer_peer', 'beta_healthy'):
            self.console('plugman unload ' + name, name + ' выгружен')
        self.wait_log('sched ready true/false/false true/false/false false/false/true')
        self.wait_log('sched done false/false/false false/false/true false/false/true false/true/true')
        for marker in ('before enable false', 'AccessProbe v1.3/AccessProbe/1.3/Visits/probe.AccessPlugin/true',
                       'scheduled true/true/true/false', 'named main', 'named server', 'named commands',
                       'named starting', 'named started', 'named tick start', 'named tick end'):
            self.wait_log(marker)
        self.wait_log('currentTimeMillis')
        self.wait_log('mixins')
        self.wait_log('глубина вызовов')
        self.wait_log('не читается JAR')
        self.wait_log('уже занял плагин jarwelcome')
        self.console('plugman list', 'Загружено (11)', 'jarwelcome 1.0', 'tunnels 1.0', 'spin 1',
                     'ordera 1.0', 'orderb 1.0',
                     'accessprobe 1.3', 'named_events 1.0', 'modinfo 2.3.4-test',
                     'hintsprobe 1.0', 'jarscheduled 1.0', 'valuesprobe 1.0')
        for label in ('locked', 'ld', 'vis', 'visits'):
            self.console(label, 'нет прав')
        self.console('plugman info jarwelcome', 'JAR Bukkit', '/jarhi', '/jhi', '/jaradmin')
        self.console('plugman info tunnels', 'JAR Fabric', '/tunnels')
        self.console('jaradmin', 'operator Console')
        self.console('ja rights', 'JarWelcome/O/true/true/true')
        self.console('tunnels extra', 'не принимает аргументов')
        self.console('jhi probe', 'console/Console/jhi/probe/5/1/0')
        self.console('tunnels', 'tunnels/Console/0')
        self.wait_log('bukkit delayed 0')
        self.console('hx source', 'sender/true/false/false/true/true')
        self.command('forceload add 3 2')
        self.console('setblock 3 102 2 minecraft:command_block{Command:"hx source",auto:1b}',
                     '[@: sender/false/true/false/false/false]')
        self.command('setblock 3 102 2 air', 'forceload remove 3 2')
        self.console('say command-source-done', '[Server] command-source-done')
        reference = self.reference(jars)
        if schemas:
            self.network(port, schemas, first, work, wasm, reference)
        self.console('plugman stats', 'jarwelcome (JAR)', 'tunnels (JAR)')
        self.console('jarspin', 'лимит операций JAR', 'расширение выгружено')
        self.console('plugman list', 'Загружено (10)')
        self.console('tunnels', 'tunnels/Console/0')
        self.console('plugman unload jarwelcome', 'bukkit disabled', 'jarwelcome выгружен')
        # После фильтрации уже работающих JAR в список доступных не должен
        # попадать 65-й файл, который ручная загрузка не сможет открыть.
        n = sum(p.suffix.lower() == '.jar' and p.is_file()
                for folder in ('mods', 'plugins') for p in (work/folder).iterdir())
        fillers = [work / 'plugins' / f'zz-window-{i:02}.jar' for i in range(n + 1, 66)]
        require(len(fillers) >= 2, 'мало места для проверки границы 64 JAR')
        try:
            for f in fillers:
                f.touch(exist_ok=False)
            begin = len(self.log.read_text(errors='replace'))
            self.console('plugman list', 'zz-window-64.jar')
            self.console('say jar-window-end', '[Server] jar-window-end')
            require('zz-window-65.jar' not in self.log.read_text(errors='replace')[begin:],
                    'список JAR предлагал недоступный для загрузки файл')
            self.console('plugman load zz-window-65.jar', 'нет такого плагина')
        finally:
            for f in fillers:
                f.unlink(missing_ok=True)
        # У мода имя файла совпадает с id плагина. Файл явно выбирается
        # расширением .jar, а короткое имя должно найти настоящий id.
        decoy = work / 'mods' / 'JarWelcome.jar'
        shutil.copyfile(jars/'fabric.jar', decoy)
        try:
            same_name = work / 'plugins' / decoy.name
            shutil.copyfile(jars/'bukkit.jar', same_name)
            try:
                self.console('plugman load JarWelcome.jar', 'несколько JAR с таким именем')
            finally:
                same_name.unlink()
            self.console('plugman load JarWelcome.jar', 'tunnels уже загружен')
            self.console('plugman load JarWelcome', 'bukkit enabled', 'Загружен jarwelcome')
        finally:
            decoy.unlink()
        self.console('ja gc', 'gc/1')
        plugin = work / 'plugins' / 'welcome-1.0.jar'
        plugin.write_bytes(b'bad replacement')
        self.console('plugman reload jarwelcome', 'старая версия продолжает работать')
        self.console('ja alive', 'console/Console/ja/alive/5/1/0')
        shutil.copyfile(jars/'bukkit.jar', plugin)
        self.console('plugman reload jarwelcome', 'bukkit disabled 1', 'bukkit enabled', 'перезагружен jarwelcome')
        self.console('ja reset', 'console/Console/ja/reset/5/1/0')
        self.console('plugman reload all', 'Перезагружено плагинов: 10')
        self.console('tunnels', 'tunnels/Console/0')
        if schemas:
            # Оставляем подключение до stop. Этот экземпляр мода должен увидеть
            # SERVER_STOPPING с одним игроком, затем DISCONNECT и SERVER_STOPPED.
            def again(sock, table):
                client = Player(sock, table, 'AliceTest', first, self.report['rows'])
                client.phase = 'rejoin'
                return client
            joined = len(self.log.read_text(errors='replace'))
            peer = connect(port, schemas[first], again, version=first, username='AliceTest',
                           login_uuid=bytes([first % 256, len('AliceTest')]) * 8)
            self.clients.append(peer)
            self.pump(15, lambda: peer.position and peer.has('Добро пожаловать, AliceTest ✨ 1'))
            self.wait_log('fabric join 1', joined)
            self.wait_log('mods query/3/true/true/true/false/false', joined)
            self.phase('post-reload')
            peer.command('tunnels')
            self.pump(6, lambda: peer.has('tunnels/AliceTest/1 attempts=0 cancelled=0'))
            self.report['checks'].append('connected at stop')


def preflight(args, work, env, out, report):
    def check(root, expected, *needles):
        before = {p.relative_to(work): digest(p) if p.is_file() else None for p in work.rglob('*')}
        cmd = [str(args.binary.resolve()), '--check-jars', *root]
        result = subprocess.run(cmd, cwd=work, env=env, stdin=subprocess.DEVNULL,
                                capture_output=True, text=True, timeout=20)
        require(result.returncode == expected, f'{cmd} {result.returncode} {result.stderr}')
        for needle in needles:
            require(needle in result.stdout, f'проверка пропустила {needle!r}')
        after = {p.relative_to(work): digest(p) if p.is_file() else None for p in work.rglob('*')}
        require(before == after, 'проверка изменила рабочую папку')
        require(all(marker not in result.stdout for marker in ('bukkit enabled', 'fabric main', 'named main',
                                                               'before enable', 'mods self/', 'sched ready')),
                'проверка запустила расширение')
        report['checks'].append('preflight ' + ', '.join(needles))
        return result.stdout

    text = check([], 1, 'OK  mods/tunnels.jar', 'OK  plugins/welcome-1.0.jar', 'currentTimeMillis',
                 'mixins', 'не читается JAR', 'OK  plugins/cycle.jar', 'OK  plugins/access.jar',
                 'OK  mods/named.jar', 'OK  mods/modinfo.jar', 'OK  plugins/hints.jar',
                 'OK  plugins/scheduled.jar', 'OK  plugins/order-a.jar', 'OK  plugins/order-b.jar',
                 'OK  mods/alpha_fault.jar', 'OK  mods/beta_healthy.jar', 'OK  mods/observer_peer.jar',
                 'OK  mods/aa_late.jar', 'OK  plugins/values.jar', 'Перевод прошли 17 из 20')
    require('.disabled' not in text, 'прочитан выключенный файл')
    (out/'preflight.txt').write_text(text)
    with tempfile.TemporaryDirectory(dir=work, prefix='сервер с пробелами ') as name:
        sample = Path(name)
        check([name], 0, 'нет JAR')
        (sample/'plugins').mkdir()
        (sample/'mods').mkdir()
        shutil.copyfile(args.jars/'bukkit.jar', sample/'plugins'/'Добро.JAR')
        shutil.copyfile(args.jars/'fabric.jar', sample/'mods'/'Шахты.jar')
        check([name], 0, 'Добро.JAR', 'Шахты.jar', 'Перевод прошли 2 из 2')
        shutil.copyfile(args.jars/'fabric.jar', sample/'mods'/'Я ещё одна копия.jar')
        check([name], 1, 'OK  mods/Шахты.jar', 'ОШИБКА  mods/Я ещё одна копия.jar',
              'повтор id Fabric (tunnels)', 'Перевод прошли 2 из 3')
        check([name, name], 1)


def check_layout(work, legacy, network, report):
    root = work / ('world' if legacy else 'Проба мира')
    terrain = root if legacy else root/'dimensions/minecraft/overworld'
    players = root / ('playerdata' if legacy else 'players/data')
    properties = 'config/server.properties' if legacy else 'server.properties'
    require((work/properties).is_file() and (root/'level.dat').is_file(), 'настройки или данные мира')
    require(not (work/('server.properties' if legacy else 'config/server.properties')).exists(),
            'появился второй файл настроек')
    manifest = json.loads((root/'mcsa-world.json').read_text(encoding='utf-8'))
    require(manifest.get('directories', 'legacy') == ('legacy' if legacy else 'dimensions'),
            'формат папок не записан')
    if not legacy:
        require(not (work/'world').exists() and not (root/'playerdata').exists()
                and not (root/'region').exists(), 'запись в старое место')
        for folder in ('datapacks','players/stats','players/data','players/advancements','data/minecraft'):
            require((root/folder).is_dir(), f'нет {folder}')
    for path in ('ops.json', 'banned-ips.json', 'banned-players.json', 'whitelist.json', 'usercache.json'):
        require(isinstance(json.loads((work/path).read_text(encoding='utf-8')), list), f'список {path}')
    log = (work/'logs/latest.log').read_text(encoding='utf-8')
    require('Готово (' in log and '\x1b' not in log, 'журнал сервера')
    if network:
        cache = json.loads((work/'usercache.json').read_text(encoding='utf-8'))
        require(sorted(r['name'] for r in cache) == ['AliceTest', 'BobTest'], 'нет игроков в usercache')
        require(len(list(players.glob('*.mcrw'))) == 2, 'сохранения игроков')
        require(any((terrain/'region').glob('*.mcs')), 'сохранения регионов')
    report['checks'].append(f'layout {properties} {root.name}')


def configure(work, port, legacy=False, disabled=False):
    (work/'config/mcsa.properties').write_text(
        'java-version=26.3\nsend-error-reports=false\nauth-enabled=false\nauth-premium=false\n'
        'offline-license-mode=disabled\nbedrock-port=0\nprefetch-chunks=0\nconsole-colors=never\n'
        + ('jar-runtime=false\n' if disabled else ''), encoding='utf-8')
    (work/'config/skins.toml').write_text('mojang=false\nely=false\n')
    (work/('config/server.properties' if legacy else 'server.properties')).write_text(
        f'server-ip=127.0.0.1\nserver-port={port}\nonline-mode=false\nwhite-list=false\n'
        'enforce-secure-profile=false\nnetwork-compression-threshold=-1\nlevel-type=minecraft:flat\n'
        'level-seed=1\nview-distance=3\nsimulation-distance=3\nspawn-protection=0\ngamemode=creative\n'
        'max-players=4\npause-when-empty-seconds=0\nmax-tick-time=0\n'
        + ('' if legacy else 'level-name=Проба мира\n'), encoding='utf-8')
    env = {'PATH': str(work/'empty-path'), 'HOME': str(work), 'LANG': 'C.UTF-8'}
    require(shutil.which('java', path=env['PATH']) is None, 'в PATH сервера осталась Java')
    return env


def run(args, disabled):
    mode = 'disabled' if disabled else 'enabled'
    port = args.port + int(disabled)
    require(26000 <= port < 30000, 'нужен отдельный тестовый порт')
    with socket.socket() as test:
        test.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        test.bind(('127.0.0.1', port))
    out = args.output / mode
    out.mkdir(parents=True, exist_ok=False)
    report = dict(sha256=digest(args.binary), mode=mode, port=port, checks=[], rows=[], commands=[], jars={})
    schemas = {}
    if args.schema774 and args.schema777 and not disabled:
        schemas = {774: schema(args.schema774,774), 777: schema(args.schema777,777)}
    with tempfile.TemporaryDirectory(prefix='mcsa-jar-check-') as name:
        work = Path(name)
        for folder in ('config','plugins','mods','empty-path'):
            (work/folder).mkdir()
        for src, dst in [
            ('bukkit', 'plugins/welcome-1.0.jar'), ('fabric', 'mods/tunnels.jar'),
            ('access', 'plugins/access.jar'), ('named', 'mods/named.jar'),
            ('modinfo', 'mods/modinfo.jar'), ('hints', 'plugins/hints.jar'),
            *((name, 'mods/' + name + '.jar') for name in ('aa_late', 'alpha_fault', 'beta_healthy', 'observer_peer')),
            ('scheduled', 'plugins/scheduled.jar'), ('values', 'plugins/values.jar'),
            ('order-a', 'plugins/order-a.jar'), ('order-b', 'plugins/order-b.jar'),
            ('spin', 'plugins/spin.jar'), ('blocked', 'plugins/blocked.jar'),
            ('cycle', 'plugins/cycle.jar'), ('mixin', 'mods/mixin.jar'),
            ('conflict', 'plugins/z-conflict.jar'), ('sdk', 'mods/sdk.jar.disabled'),
        ]:
            shutil.copyfile(args.jars / (src + '.jar'), work/dst)
            report['jars'][dst] = digest(work/dst)
        (work/'plugins/bad.jar').write_bytes(b'bad archive')
        legacy = disabled or args.legacy
        env = configure(work, port, legacy, disabled)
        if not disabled:
            preflight(args, work, env, out, report)
        log = out/'server.log'
        with log.open('wb') as stream:
            server = subprocess.Popen([str(args.binary.resolve())], cwd=work, stdin=subprocess.PIPE, stdout=stream,
                                      stderr=subprocess.STDOUT, text=True, env=env, start_new_session=True)
        session = Check(server, report, log)
        try:
            if disabled:
                session.wait_log('Готово (',timeout=120)
                session.console('plugman list', 'Загружено (0)')
                session.console('plugman load jarwelcome', 'нет такого плагина')
            else:
                session.test(work,args.jars,port,schemas,args.first,args.wasm_protection)
        finally:
            try:
                report['stop'] = stop_server(server)
            finally:
                for peer in session.clients:
                    peer.sock.close()
            report['exit'] = server.returncode
            (out/'result.json').write_text(json.dumps(report,ensure_ascii=False,indent=2))
        require(report['stop']=='stop-and-stdin-eof' and server.returncode == 0, 'остановка сервера')
        text = log.read_text(errors='replace')
        for s in ('panicked at', 'forbidden action leaked', 'uncommitted spin action', 'mod-fixture started',
                  'mods unexpected', 'sched unexpected', 'unexpected completion side effect', 'unexpected task',
                  'CANCEL_FAILED', 'order fault leaked', 'order budget leaked',
                  'startup late accepted', 'startupcheck/aa_late', 'startupcheck/alpha_fault'):
            require(s not in text, f'неожиданное действие {s}')
        if disabled:
            require(all(s not in text for s in ('bukkit enabled', 'fabric main', 'named main', 'before enable',
                                                'mods self/', 'sched ready')),
                    'JAR включён при запрете')
        else:
            instances = 3 if schemas else 2
            for s,n in [('bukkit enabled',4),('bukkit disabled',4),('fabric started',2),('fabric stopping',2),
                        ('named main',2), ('named server',2), ('named stopping',2), ('named stopped',2),
                        ('mods self/',2), ('sched ready',2),
                        ('before enable false',instances), ('after disable false',instances)]:
                require(text.count(s)==n, f'{s} ожидалось {n}, получено {text.count(s)}')
            mixed = int(args.wasm_protection is not None)
            for s,n in [('named play join',3), ('named player join',3), ('named play disconnect',3),
                        ('named player leave',3), ('named before',11+mixed), ('named after',4+mixed),
                        ('named canceled',7+2*mixed)]:
                require(text.count(s) == (n if schemas else 0), f'событие {s}, получено {text.count(s)}')
            require(text.index('named tick start') < text.index('sched once') < text.index('named tick end'),
                    'планировщик вышел за границы событий Fabric')
            report['checks'].append('start tasks end')
            stop = text[text.rindex('Остановка сервера'):]
            require(stop.index('named stopping') < stop.index('Сохранение игроков')
                    < stop.index('bukkit disabled') < stop.index('Сохранение мира')
                    < stop.index('Мир сохранён') < stop.index('named stopped'), 'порядок остановки')
            report['checks'].append('stopping players plugins saved stopped')
            if schemas:
                for event, phases in [('join', ['B low', 'A normal', 'B monitor']),
                                      ('quit', ['A lowest', 'B high', 'A monitor'])]:
                    for player, count in [('AliceTest', 2), ('BobTest', 1)]:
                        actual = [line.partition('order ')[2].strip() for line in text.splitlines()
                                  if f'order {event} ' in line and line.endswith(player)]
                        require(actual == [f'{event} {phase} {player}' for phase in phases] * count,
                                f'{player} {event} порядок обработчиков {actual}')
                        report['checks'].append(f'{event} ordered {player}')
                require(stop.index('fabric stopping 1') < stop.index('fabric quit 0')
                        < stop.index('Сохранение мира'), 'порядок выхода последнего игрока')
                report['checks'].append('stopping before disconnect')
        for path, want in report['jars'].items():
            require(digest(work/path) == want, f'изменился {path}')
        require(not list(work.rglob('*.class')), 'файлы класса не должны появляться на диске')
        check_layout(work, legacy, bool(schemas), report)
        report['status'] = 'pass'
        report['log_sha256'] = digest(log)
        (out/'result.json').write_text(json.dumps(report,ensure_ascii=False,indent=2))
        print(mode, len(report['checks']), 'checks, clean stop, original JARs unchanged', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary',type=Path,required=True)
    parser.add_argument('--jars',type=Path,required=True)
    parser.add_argument('--output',type=Path,required=True)
    parser.add_argument('--port',type=int,required=True)
    parser.add_argument('--schema774',type=Path)
    parser.add_argument('--schema777',type=Path)
    parser.add_argument('--wasm-protection',type=Path,help='компонент примера protect_spawn.wasm')
    parser.add_argument('--first',type=int,choices=(774,777),default=774)
    parser.add_argument('--legacy',action='store_true')
    args = parser.parse_args()
    require(bool(args.schema774)==bool(args.schema777), 'укажите обе таблицы протоколов')
    if args.wasm_protection:
        require(args.schema774 and args.wasm_protection.is_file(), 'для проверки WASM нужны компонент и обе таблицы')
    require(not args.output.exists(), 'используйте новую папку отчёта')
    for disabled in (False,True):
        run(args,disabled)


if __name__ == '__main__':
    main()
