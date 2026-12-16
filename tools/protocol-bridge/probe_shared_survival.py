#!/usr/bin/env python3
"""Проверки одного мира 26.3 с двумя игроками или отдельного оригинала.

Запускает сервер в пустом временном каталоге. У оригинала оба игрока
одной версии. Сохраняет только выбранные пакеты, команды и журнал сервера.
"""
import argparse
import hashlib
import io
import json
from pathlib import Path
import socket
import struct
import subprocess
import tempfile
import time

from probe_core_776 import stop_server
from probe_gameplay import Client, connect, packed, string
from probe_level_events_original import event, ROOT
from shared_appearances import Appearances
from shared_effects import run_effects
from shared_hud import early_hud, hud_update, run_hud, subscribe_early
from shared_motion import run_fall
from shared_pats import pat_frame, run_pats
from shared_pickups import run_pickup
from shared_races import install_demo, race_frame, run_races
from shared_respawn import run_respawn
from shared_stations import CASES as STATIONS, run_station
from shared_stonecutter import menu, run_stonecutter, visible_recipes
from smoke import read_varint, varint


JAR_SHA1 = {774: '64bb6d763bed0a9f1d632ec347938594144943ed',
            777: '33680f5f2ac32864d6d7cf5e56a705fdb3e05f4c'}
HOST = '127.0.0.1'
PEERS = ('AliceTest', 'BobTest')
POSITION = (0, 100, 2)
PICKUPS = ('arrow', 'trident', 'piglin')
CASES = ('campfire', 'xp', 'anvil', 'anvil-survival', 'grindstone', 'xp-far',
         *PICKUPS, *STATIONS, 'stonecutter', 'creative', 'effects', 'respawn')


def require(ok, message):
    if not ok:
        raise ValueError(message)


def schema(path, version):
    if version == 774:
        source = ROOT / 'tools/protocol-bridge/step1-sources-774.json'
        entry = json.loads(source.read_text())['protocol']
    else:
        source = ROOT / 'tools/blackbox/ci/sources-777.json'
        entry = next(row for row in json.loads(source.read_text())['json_files']
                     if row['file'] == 'protocol.json')
    raw = path.read_bytes()
    require(len(raw) == entry['bytes'] and hashlib.sha256(raw).hexdigest() == entry['sha256'],
            f'не тот protocol.json для {version}')
    return json.loads(raw)


def integers(payload, count):
    data = io.BytesIO(payload)
    values = tuple(read_varint(data.read) for _ in range(count))
    require(not data.read(), 'лишние данные в пакете')
    return values


def check_station_result(rows, name, peer, version):
    """Слот 38 — последняя ячейка панели в меню с тремя ячейками станка.

    После Shift-щелчка исходные ячейки пусты. На 26.3 ядро может сообщить
    это изменениями отдельных ячеек вместо полного снимка оригинала.
    """
    sword = varint({774: 931, 777: 1045}[version])
    # Взято из обычного window_items двух оригиналов после переименования.
    patch = b'\1\0\6\x08\x00\x05Trial' if name == 'anvil' else b'\0\0'
    result = b'\1' + sword + patch
    final = {}
    window = None
    for row in rows:
        if row['peer'] != peer or row['name'] not in ('open_window', 'set_slot', 'window_items'):
            continue
        data = io.BytesIO(bytes.fromhex(row['hex']))
        current = read_varint(data.read)
        if row['name'] == 'open_window':
            window = current
            final.clear()
            continue
        if current != window:
            continue
        read_varint(data.read)  # номер ревизии
        if row['name'] == 'window_items':
            require(read_varint(data.read) == 39, 'неверный размер меню')
            final.clear()
            if data.read() == bytes(38) + result + b'\0':
                final = {0: b'\0', 2: b'\0', 38: result}
        else:
            index, = struct.unpack('>h', data.read(2))
            final[index] = data.read()
    require(window and final.get(0) == final.get(2) == b'\0' and final.get(38) == result,
            f'{name}: не подтверждены расход и результат в меню {window}: {final}')


class Peer(Client):
    def __init__(self, sock, protocol, name, version, rows):
        super().__init__(sock, protocol)
        self.name, self.version, self.rows = name, version, rows
        self.phase, self.sequence = 'join', 0
        self.id = self.window = None
        self.health = None
        self.markers = set()
        self.alive = 0
        self.level = self.xp = 0
        self.recipes = None
        self.recipe_updates = 0
        self.early_hud = False

    def confirm_teleport(self, teleport, values):
        if self.early_hud:
            subscribe_early(self)
            self.early_hud = False
        extra = struct.pack('>dddff', *values) if self.version == 777 else b''
        self.send('teleport_confirm', varint(teleport) + extra)

    def observe_packet(self, name, payload):
        if name == 'respawn':
            self.send('player_loaded')
        if name == 'update_health':
            self.health = struct.unpack('>f', payload[:4])[0]
        if (name in ('position', 'spawn_position', 'respawn', 'update_health', 'death_combat_event')
                or (name == 'system_chat' and b'death.attack.' in payload)) and self.phase.startswith('respawn-'):
            self.rows.append(dict(peer=self.name, version=self.version, phase=self.phase,
                                  name=name, hex=payload.hex()))
        if name == 'custom_payload':
            pat = pat_frame(payload)
            if pat is not None:
                self.rows.append(dict(peer=self.name, version=self.version, phase=self.phase,
                                      name=name, pat_channel=pat[0], hex=pat[1].hex()))
        if name == 'custom_payload' and self.phase in ('join', 'apple-early', 'apple-hud', 'race-demo', 'race-absent'):
            race = race_frame(payload)
            if race is not None:
                self.rows.append(dict(peer=self.name, version=self.version, phase=self.phase,
                                      name=name, race_channel=race[0], menu=race[1]))
            update = hud_update(payload)
            if update is not None:
                self.rows.append(dict(peer=self.name, version=self.version, phase=self.phase,
                                      name=name, channel=update[0], hex=update[1].hex()))
        if (name == 'tile_entity_data' and self.phase == 'trial-spawner'
                and payload[:8] == packed(*POSITION) and len(payload) <= 512):
            self.rows.append(dict(peer=self.name, version=self.version, phase=self.phase,
                                  name=name, hex=payload.hex()))
        if name == 'declare_recipes':
            self.recipes = visible_recipes(payload, self.version)
            self.recipe_updates += 1
        if name == 'ping':
            self.send('pong', payload)
        if name in ('system_chat', 'profileless_chat', 'disguised_chat') and b'survival-check-' in payload:
            self.markers.add(payload.split(b'survival-check-', 1)[1][:6])
        if name == 'keep_alive':
            self.alive += 1
        if name == 'experience':
            self.level, self.xp = integers(payload[4:], 2)
        if name == 'login':
            self.id, = struct.unpack('>i', payload[:4])
        if name == 'open_window':
            self.window = read_varint(io.BytesIO(payload).read)
        if name == 'spawn_entity':
            data = io.BytesIO(payload)
            entity = read_varint(data.read)
            data.read(16)
            self.rows.append(dict(peer=self.name, version=self.version, phase=self.phase,
                                  name=name, entity=entity, kind=read_varint(data.read)))
        if name in ('world_event', 'collect', 'experience', 'entity_destroy', 'set_slot',
                    'set_cursor_item', 'set_player_inventory', 'window_items', 'open_window',
                    'craft_progress_bar', 'kick_disconnect', 'block_changed_ack',
                    'entity_effect', 'remove_entity_effect'):
            row = dict(peer=self.name, version=self.version, phase=self.phase, name=name)
            if name == 'world_event':
                row.update(event(payload))
            elif name == 'collect':
                row['item'], row['by'], row['count'] = integers(payload, 3)
            if len(payload) <= 1024:
                row['hex'] = payload.hex()
            self.rows.append(row)

    def use(self, at=POSITION):
        self.sequence += 1
        self.send('block_place', b'\0' + packed(*at) + b'\1' + struct.pack('>fff', .5, 1., .5)
                  + b'\0\0' + varint(self.sequence))

    def click(self, slot, mode=0):
        require(self.window, 'окно не открыто')
        # Незнакомая ревизия запрашивает полный снимок вместо клиентского прогноза.
        self.send('window_click', varint(self.window) + varint(-1)
                  + struct.pack('>hb', slot, 0) + varint(mode) + b'\0\0')

    def close_menu(self):
        require(self.window, 'закрытое окно')
        self.send('close_window', varint(self.window))
        self.window = None


class Session:
    def __init__(self, server, report):
        self.server = server
        self.report = report
        self.clients = []
        self.check_id = 0

    def command(self, *commands):
        for command in commands:
            self.report['commands'].append(command)
            self.server.stdin.write(command + '\n')
        self.server.stdin.flush()

    def pump(self, delay, ready=None):
        deadline = time.monotonic() + delay
        while time.monotonic() < deadline:
            for peer in self.clients:
                try:
                    peer.pump(.02)
                except (OSError, EOFError) as error:
                    raise RuntimeError(f'{peer.name} ({peer.version}), {peer.phase}: {error}') from error
            if ready and ready():
                return
        if ready:
            raise TimeoutError(f'не выполнено условие {self.clients[0].phase}')

    def phase(self, name):
        for client in self.clients:
            client.phase = name

    def check_chat(self):
        self.check_id += 1
        marker = f'{self.check_id:06}'
        self.command('say survival-check-' + marker)
        self.pump(4, lambda: all(marker.encode() in p.markers for p in self.clients))

    def start(self):
        self.command('gamerule minecraft:spawn_mobs false', 'time set noon', 'weather clear',
                     'fill -5 99 -5 5 99 5 stone',
                     f'tp {PEERS[0]} 0.5 100 0.5 0 25', f'tp {PEERS[1]} 2.5 100 0.5 0 25')
        self.pump(5, lambda: all(c.position and c.position[1] == 100 for c in self.clients))
        self.check_chat()
        self.pump(.35)

    def creative(self):
        """Управляем обычной ячейкой рядом с одной новой плитой 26.3."""
        actor, observer = self.clients
        mixed = not self.report['original'] and actor.version == 774
        stick = {774: 946, 777: 1060}
        slab = {774: 293, 777: 721}
        block = 'quartz_slab' if self.report['original'] and actor.version == 774 else 'white_concrete_slab'
        self.command(f'gamemode creative {actor.name}', f'clear {actor.name}', f'clear {observer.name}',
                     'setblock 0 100 2 air', 'setblock 1 100 2 air', 'setblock 0 100 2 chest',
                     f'item replace entity {actor.name} hotbar.0 with {block} 3')
        self.check_chat()
        self.pump(.5)

        def place(index, kind, count):
            actor.send('set_creative_slot', struct.pack('>h', index) + varint(count)
                       + varint(kind) + b'\0\0')
        place(37, stick[actor.version], 7)
        if mixed:
            # Нельзя превратить заменитель старого клиента в новую стопку кварца.
            place(38, slab[774], 3)
            place(36, stick[774], 1)
            place(-1, slab[774], 3)
        self.pump(.45)
        rows = self.report['rows']
        begin = len(rows)
        actor.use()
        self.pump(3, lambda: actor.window is not None)
        self.pump(.3)
        snapshot = menu(rows[begin:], actor, 63)
        require(snapshot == {54: (slab[actor.version], 3), 55: (stick[actor.version], 7)},
                f'испорчена панель творческого режима {snapshot}')
        actor.click(54, 1)
        self.pump(.2)
        actor.click(55, 1)
        self.pump(.3)
        actor.close_menu()
        self.pump(.2)
        begin = len(rows)
        observer.use()
        self.pump(3, lambda: observer.window is not None)
        self.pump(.3)
        snapshot = menu(rows[begin:], observer, 63)
        require(snapshot == {0: (slab[observer.version], 3), 1: (stick[observer.version], 7)},
                f'не совпал обмен через сундук {snapshot}')
        observer.close_menu()
        self.pump(.2)
        self.check_chat()

    def test(self, name):
        self.phase(name)
        if name in ('apple-early', 'apple-hud', 'effects', 'respawn', 'mob-steps', 'mob-landings'):
            if name in ('mob-steps', 'mob-landings'):
                run_fall(self, matrix=name == 'mob-landings')
            elif name == 'respawn':
                run_respawn(self)
            elif name == 'effects':
                run_effects(self)
            elif name == 'apple-early':
                early_hud(self)
            else:
                run_hud(self)
            self.report['passed'].append(name)
            print(name, 'ok', flush=True)
            return
        actor, watcher = self.clients
        start_xp = actor.xp
        offsets = [len(c.records) for c in self.clients]
        if name in PICKUPS or name in STATIONS or name in ('stonecutter', 'creative'):
            if name in STATIONS:
                run_station(self, name)
            elif name == 'creative':
                self.creative()
            elif name == 'stonecutter':
                run_stonecutter(self)
            else:
                run_pickup(self, name)
            self.report['passed'].append(name)
            print(name, 'ok', flush=True)
            return
        survival = name == 'anvil-survival'
        block = 'anvil' if survival else name
        mode = 'survival' if survival else 'creative'
        self.command(f'gamemode {mode} {actor.name}', f'clear {actor.name}', 'setblock 0 100 2 air')
        if survival:
            self.command(f'experience set {actor.name} 6 levels')
            self.pump(3, lambda: actor.level == 6)
        self.pump(.3)
        if name in ('xp', 'xp-far'):
            if name == 'xp-far':
                self.command(f'tp {watcher.name} 256.5 100 0.5 0 25')
                self.pump(5, lambda: watcher.position[0] == 256.5)
                self.pump(.5)
            self.command('summon experience_orb 0.5 100 0.5 {Value:3}')
            self.pump(1.3)
            if name == 'xp-far':
                self.command(f'tp {watcher.name} 2.5 100 0.5 0 25')
                self.pump(5, lambda: watcher.position[0] == 2.5)
        elif name == 'campfire':
            self.command('setblock 0 100 2 campfire[lit=true]',
                         f'item replace entity {actor.name} weapon.mainhand with wooden_shovel 1')
            self.pump(.45)
            actor.use()
            self.pump(.7)
        elif block in ('anvil', 'grindstone'):
            self.command(f'setblock 0 100 2 {block}',
                         f'item replace entity {actor.name} weapon.mainhand with iron_sword 1')
            if name == 'grindstone':
                self.pump(.35)
                self.command(f'enchant {actor.name} sharpness 1')
            self.pump(.45)
            actor.use()
            self.pump(3, lambda: actor.window is not None)
            self.pump(.25)
            actor.click(30, 1)
            self.pump(.35)
            if block == 'anvil':
                actor.send('name_item', string('Trial'))
                self.pump(.35)
            actor.click(2, 1)
            self.pump(.7)
            actor.close_menu()
        else:
            raise ValueError(name)
        self.check_chat()
        rows = [r for r in self.report['rows'] if r['phase'] == name]
        if name in ('xp', 'xp-far'):
            found = [r for r in rows if r['name'] == 'collect' and r['by'] == actor.id and r['count'] == 1]
            expected_peers = {actor.name} if name == 'xp-far' else set(PEERS)
            require({r['peer'] for r in found} == expected_peers and len(found) == len(expected_peers),
                    f'не совпал подбор XP {found}')
            require(len({r['item'] for r in found}) == 1, 'разные номера шарика')
            require(actor.xp == start_xp + 3, f'опыт {start_xp} → {actor.xp}')
        else:
            expected = {'campfire': 1009, 'anvil': 1030, 'grindstone': 1042}[block]
            events = [r for r in rows if r['name'] == 'world_event' and r['effect'] == expected]
            require({r['peer'] for r in events} == set(PEERS), f'нет события {expected}: {events}')
            for row in events:
                require(row['data'] == 0 and not row['global']
                        and row['packed_position'] == int.from_bytes(packed(*POSITION), 'big'), str(row))
            if name == 'campfire':
                for peer, start in zip(self.clients, offsets):
                    states = [r['state'] for r in peer.records[start:] if r['name'] == 'block_change'
                              and r['position'] == list(POSITION)]
                    # Закреплённые blocks.json, начальное состояние и тёмный костёр.
                    lit = {774: 20678, 777: 24237}[peer.version]
                    require(lit in states and states[-1] == lit + 4, f'костёр {peer.version}: {states}')
            else:
                check_station_result(rows, block, actor.name, actor.version)
                if survival:
                    require(actor.level == 5, f'цена переименования 6 → {actor.level}')
                if name == 'grindstone':
                    require(actor.xp == start_xp + 1, 'точило не вернуло ожидаемый опыт')
        self.report['passed'].append(name)
        print(name, 'ok', flush=True)


def run(args):
    original = args.jar is not None
    cases = args.cases or CASES
    require(not (original and any(case.startswith('apple-') for case in cases)),
            'сценарии AppleSkin предназначены для пары клиентов на проверяемом ядре')
    require('apple-early' not in cases or cases == ['apple-early'],
            'раннюю регистрацию нужно проверять отдельно на чистом входе')
    require('mob-landings' not in cases or cases == ['mob-landings'],
            'падение с разных высот проверяется отдельно с двумя наблюдателями')
    if any(case in ('race-demo', 'race-absent') for case in cases):
        require(not original and len(cases) == 1, 'меню проверяется отдельно на чистом сервере ядра')
    if 'pat' in cases:
        require(not original and len(cases) == 1, 'PatPat проверяется отдельно на чистом сервере ядра')
    other = {774: 777, 777: 774}[args.version]
    versions = (args.version, args.version if original else other)
    require((774 not in versions or args.schema774 is not None)
            and (777 not in versions or args.schema777 is not None), 'не указан путь к protocol.json')
    schemas = {v: schema(args.schema774 if v == 774 else args.schema777, v) for v in set(versions)}
    binary = (args.jar if original else args.binary).resolve(strict=True)
    identity = binary.read_bytes()
    if original:
        require(hashlib.sha1(identity).hexdigest() == JAR_SHA1[args.version], 'не тот сервер')
    report = dict(versions=versions, original=original,
                  sha256=hashlib.sha256(identity).hexdigest(), commands=[], rows=[], passed=[], status='fail')
    del identity
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=False)
    port = args.port
    require(26000 <= port < 30000, 'ожидался отдельный тестовый порт')
    with socket.socket() as check:
        check.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        check.bind((HOST, port))
    with tempfile.TemporaryDirectory(prefix='mcsa-shared-play-') as name:
        work = Path(name)
        config = work if original else work / 'config'
        config.mkdir(exist_ok=True)
        if original:
            (work / 'eula.txt').write_text('eula=true\n')
            argv = [str(args.java), '-Xmx1G', '-XX:ActiveProcessorCount=2', '-jar', str(binary), 'nogui']
        else:
            (config / 'mcsa.properties').write_text(
                'java-version=26.3\nsend-error-reports=false\nauth-enabled=false\nauth-premium=false\n'
                'offline-license-mode=disabled\nbedrock-port=0\nprefetch-chunks=0\n'
                + ('debug=true\n' if args.debug_server else ''))
            (config / 'skins.toml').write_text('mojang=false\nely=false\n')
            if 'race-demo' in cases:
                report['module_sha256'] = install_demo(ROOT, work)
            argv = [str(binary)]
        (config / 'server.properties').write_text(
            f'server-ip={HOST}\nserver-port={port}\nonline-mode=false\nwhite-list=false\n'
            'enforce-secure-profile=false\nnetwork-compression-threshold=-1\nlevel-type=minecraft:flat\n'
            'level-seed=1\nview-distance=3\nsimulation-distance=3\nspawn-protection=0\ngamemode=creative\n'
            'max-players=4\npause-when-empty-seconds=0\nmax-tick-time=0\n')
        log = out / 'server.log'
        with log.open('w') as stream:
            server = subprocess.Popen(argv, cwd=work, stdin=subprocess.PIPE, stdout=stream,
                                      stderr=subprocess.STDOUT, text=True, start_new_session=True)
        session = Session(server, report)
        try:
            deadline = time.monotonic() + 120
            while ('Done (' if original else 'Готово (') not in log.read_text(errors='replace'):
                require(server.poll() is None and time.monotonic() < deadline, 'ошибка запуска')
                time.sleep(.1)
            def join(nick, v):
                def peer(sock, protocol, username=nick, version=v):
                    result = Peer(sock, protocol, username, version, report['rows'])
                    result.early_hud = 'apple-early' in cases
                    return result
                looks = Appearances(schemas[v], v) if args.check_appearances else None
                client = connect(port, schemas[v], peer, version=v, username=nick,
                                 configuration_handler=looks.observe if looks else None,
                                 decline_known_packs=looks is not None,
                                 view_distance=3 if 'pat' in cases else 2,
                                 login_uuid=bytes([v % 256, len(nick)]) * 8)
                session.clients.append(client)
                if looks:
                    report.setdefault('appearances', []).append(looks.finish())
                session.pump(15, lambda: client.position is not None)
                session.pump(.4)
                return client
            for nick, v in zip(PEERS, versions):
                join(nick, v)
            session.start()
            for case in cases:
                if case in ('race-demo', 'race-absent', 'pat'):
                    session.phase(case)
                    if case == 'pat':
                        run_pats(session, join)
                    else:
                        run_races(session, case == 'race-demo', join)
                    session.report['passed'].append(case)
                    print(case, 'ok', flush=True)
                else:
                    session.test(case)
            if args.keepalive:
                session.phase('after')
                current = [c.alive for c in session.clients]
                session.pump(35, lambda: all(c.alive > old for c, old in zip(session.clients, current)))
                session.check_chat()
            report['status'] = 'pass'
        except BaseException as error:
            report['error'] = repr(error)
            raise
        finally:
            report['clients'] = []
            for client in session.clients:
                client.sock.close()
                report['clients'].append(dict(name=client.name, protocol=client.version, id=client.id,
                                              keepalives=client.alive, markers=len(client.markers)))
            report['stop'] = stop_server(server)
            report['exit'] = server.returncode
            if report['stop'] != 'stop-and-stdin-eof' or server.returncode != 0:
                report['status'] = 'fail'
            (out / 'result.json').write_text(json.dumps(report, indent=2, ensure_ascii=False) + '\n')
    require(report['status'] == 'pass', 'сервер некорректно остановился')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument('--binary', type=Path)
    source.add_argument('--jar', type=Path)
    parser.add_argument('--schema774', type=Path)
    parser.add_argument('--schema777', type=Path)
    parser.add_argument('--java', type=Path, default='/usr/lib/jvm/java-25-openjdk/bin/java')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--version', type=int, required=True, choices=(774, 777))
    parser.add_argument('--port', type=int, required=True)
    parser.add_argument('--cases', nargs='+', choices=(*CASES, 'apple-hud', 'apple-early', 'race-demo',
                                                        'race-absent', 'pat', 'mob-steps', 'mob-landings'))
    parser.add_argument('--keepalive', action='store_true')
    parser.add_argument('--check-appearances', action='store_true', help='сверить внешний вид мобов по версиям при входе')
    parser.add_argument('--debug-server', action='store_true', help='подробный лог локального ядра')
    run(parser.parse_args())
