"""Игрок и свидетель проверяют общие события мира. Только собственный тестовый сервер."""

import io
import struct

from probe_gameplay import packed
from shared_stonecutter import menu
from smoke import read_varint, varint


CASES = ('smithing', 'lectern', 'double-chest', 'crafter-menu', 'fall-anvil',
         'fall-dripstone', 'crafter', 'brewing', 'trial-spawner', 'vault', 'vault-far')
WORK = (0, 100, 2)


def _event(session, first, kind, timeout=4, at=WORK, data=0):
    rows = session.report['rows']
    expected = {p.name for p in session.clients}
    position = int.from_bytes(packed(*at), 'big')

    def received():
        return {r['peer'] for r in rows[first:] if r['name'] == 'world_event'
                and r['effect'] == kind and r['data'] == data and not r['global']
                and r['packed_position'] == position}
    try:
        session.pump(timeout, lambda: received() == expected)
    except TimeoutError as error:
        events = [(r['peer'], r['effect'], r['data'], r['packed_position'])
                  for r in rows[first:] if r['name'] == 'world_event']
        raise ValueError(f'не все получили событие {kind} в {at}: {events[:24]}') from error


def _smithing(session, first):
    actor = session.clients[0]
    rows = session.report['rows']
    session.command('setblock 0 100 2 smithing_table', *(
        f'item replace entity {actor.name} hotbar.{i} with {item} 1'
        for i, item in enumerate(('netherite_upgrade_smithing_template', 'diamond_pickaxe', 'netherite_ingot'))
    ))
    session.check_chat()
    session.pump(.4)
    actor.use()
    session.pump(3, lambda: actor.window is not None)
    session.pump(.3)
    for location in (31, 32, 33):
        actor.click(location, 1)
        session.pump(.3)
    template, base, ingot, tool = {
        774: (1426, 938, 909, 943),
        777: (1579, 1052, 1023, 1057),
    }[actor.version]
    preview = menu(rows[first:], actor, 40)
    if preview != {0: (template, 1), 1: (base, 1), 2: (ingot, 1), 3: (tool, 1)}:
        raise ValueError(f'неверный результат кузнечного стола {preview}')
    actor.click(3, 1)
    _event(session, first, 1044)
    session.pump(.3)
    final = menu(rows[first:], actor, 40)
    if final != {39: (tool, 1)}:
        raise ValueError(f'неверный расход на кузнечном столе {final}')
    actor.close_menu()


def _shared_menu(session, name):
    actor, observer = session.clients
    rows = session.report['rows']
    chest = name == 'double-chest'
    title = b'container.chestDouble' if chest else b'container.crafter'
    if chest:
        session.command('setblock 0 100 2 chest[facing=north,type=left]',
                        'setblock 1 100 2 chest[facing=north,type=right]',
                        f'item replace entity {actor.name} hotbar.0 with stone 6')
    else:
        session.command('setblock 0 100 2 crafter[orientation=east_up]')
    session.check_chat()
    session.pump(.4)
    starts = {}
    for peer in session.clients:
        starts[peer.name] = len(rows)
        peer.use()
        session.pump(3, lambda: peer.window is not None)
        session.pump(.2)
        raw = next(bytes.fromhex(r['hex']) for r in rows[starts[peer.name]:]
                   if r['peer'] == peer.name and r['name'] == 'open_window')
        data = io.BytesIO(raw)
        if (read_varint(data.read) != peer.window or read_varint(data.read) != (5 if chest else 7)
                or title not in data.read()):
            raise ValueError(f'неверное окно {peer.version}: {raw.hex()}')

    def slots(peer):
        return menu(rows[starts[peer.name]:], peer, 90)

    def slot_flag(peer):
        states = [bytes.fromhex(r['hex']) for r in rows[starts[peer.name]:]
                  if r['peer'] == peer.name and r['name'] == 'craft_progress_bar']
        changes = [r[-2:] for r in states if r[:-2] == varint(peer.window) + struct.pack('>h', 4)]
        return int.from_bytes(changes[-1], 'big') if changes else 0

    if chest:
        if slots(actor) != {81: (1, 6)} or slots(observer):
            raise ValueError('неверное начальное состояние двойного сундука')
        actor.click(81)
        session.pump(.25)
        actor.click(53)
        session.pump(.4)
        if not all(slots(p) == {53: (1, 6)} for p in session.clients):
            raise ValueError(f'не совпал последний слот двойного сундука {slots(actor)} {slots(observer)}')
        observer.click(53, 1)
        session.pump(.4)
        if slots(actor) or slots(observer) != {89: (1, 6)}:
            raise ValueError(f'не совпала передача через сундук {slots(actor)} {slots(observer)}')
    else:
        for peer, enabled in ((actor, False), (observer, True)):
            peer.send('set_slot_state', varint(4) + varint(peer.window) + bytes([enabled]))
            session.pump(3, lambda: all(slot_flag(p) == int(not enabled) for p in session.clients))
    for peer in session.clients:
        peer.close_menu()


def _lectern(session):
    actor, observer = session.clients
    rows = session.report['rows']
    session.command('setblock 0 100 2 lectern[facing=north,has_book=true,powered=false]'
                    '{Book:{id:"minecraft:writable_book",count:1,components:'
                    '{"minecraft:writable_book_content":{pages:["a","b","c"]}}},Page:0}')
    session.pump(.45)
    for peer in session.clients:
        peer.use()
        session.pump(3, lambda: peer.window is not None)
    session.pump(.3)
    for reader, button, page in ((actor, 2, 1), (observer, 2, 2), (observer, 1, 1)):
        first = len(rows)
        reader.send('enchant_item', varint(reader.window) + varint(button))
        _event(session, first, 1043)
        session.pump(.3)
        for peer in session.clients:
            changed = [bytes.fromhex(r['hex']) for r in rows[first:]
                       if r['name'] == 'craft_progress_bar' and r['peer'] == peer.name]
            if changed != [varint(peer.window) + struct.pack('>hh', 0, page)]:
                raise ValueError(f'{peer.name}: ожидалась смена страницы на {page}, получено {changed}')
    for peer in session.clients:
        peer.close_menu()


def _trial(session, first):
    session.command('difficulty normal', 'gamerule minecraft:spawn_mobs true',
                    'fill -5 99 -3 5 99 7 stone',
                    'setblock 0 100 2 trial_spawner{normal_config:{spawn_potentials:'
                    '[{data:{entity:{id:"minecraft:zombie",NoAI:1b,Silent:1b}},weight:1}],'
                    'total_mobs:1.0f,simultaneous_mobs:1.0f,total_mobs_added_per_player:0.0f,'
                    'simultaneous_mobs_added_per_player:0.0f,ticks_between_spawn:20,'
                    'loot_tables_to_eject:[{data:"minecraft:spawners/trial_chamber/key",weight:1}]}}')
    _event(session, first, 3013, timeout=6, data=1)
    _event(session, first, 3011, timeout=8)
    session.pump(.4)
    # У 3012 координаты выбраны случайно, но видны обоим игрокам одинаково.
    peers = {p.name for p in session.clients}
    spawned = [r for r in session.report['rows'][first:] if r['name'] == 'world_event' and r['effect'] == 3012]
    if ({r['peer'] for r in spawned} != peers or len({r['packed_position'] for r in spawned}) != 1
            or any(r['data'] != 0 or r['global'] for r in spawned)):
        raise ValueError(f'не совпали эффекты появления моба {spawned}')
    session.command('kill @e[type=minecraft:zombie]')
    _event(session, first, 3014, timeout=10)
    session.command('gamerule minecraft:spawn_mobs false', 'setblock 0 100 2 air')


def check_vault_events(rows, peers, far):
    # Число стопок зависит от добычи. Переход после последней должен быть
    # ровно один, а при втором игроке 3016 приходит только после его ухода.
    traces = [[r['effect'] for r in rows if r['name'] == 'world_event'
               and r['peer'] == peer and r['effect'] in (3015, 3016, 3017)]
              for peer in peers]
    trace = traces[0]
    if (any(t != trace for t in traces) or len(trace) < 3 or trace[0] != 3015
            or trace[-1] != (3016 if far else 3015) or set(trace[1:-1]) != {3017}):
        raise ValueError(f'неверный порядок событий хранилища {traces}')


def _vault(session, first, far):
    actor, observer = session.clients
    if far:
        session.command(f'tp {observer.name} 10.5 100 0.5 0 25')
        session.pump(3, lambda: observer.position[0] == 10.5)
    session.command('difficulty normal', f'item replace entity {actor.name} hotbar.0 with trial_key 2',
                    'setblock 0 100 2 vault[facing=north]')
    _event(session, first, 3015)
    session.pump(.4)
    actor.use()
    _event(session, first, 3017, timeout=7)
    last = len(session.report['rows'])
    _event(session, last, 3016 if far else 3015, timeout=14)
    session.pump(.25)
    rows = session.report['rows']
    check_vault_events(rows[first:], [p.name for p in session.clients], far)
    if not far:
        last = len(rows)
        session.command(f'tp {observer.name} 10.5 100 0.5 0 25')
        _event(session, last, 3016)
    session.command('setblock 0 100 2 air', f'tp {observer.name} 2.5 100 0.5 0 25')
    session.pump(3, lambda: observer.position[0] == 2.5)


def run_station(session, name):
    actor, observer = session.clients
    session.command(f'gamemode survival {actor.name}', f'gamemode creative {observer.name}',
                    'fill -1 100 1 1 105 4 air', 'kill @e[type=minecraft:item]',
                    f'clear {actor.name}', f'clear {observer.name}',
                    f'tp {actor.name} 0.5 100 0.5 0 25', f'tp {observer.name} 2.5 100 0.5 0 25')
    actor.send('held_item_slot', struct.pack('>h', 0))
    session.check_chat()
    session.pump(.4)
    rows = session.report['rows']
    first = len(rows)
    if name == 'smithing':
        _smithing(session, first)
    elif name in ('double-chest', 'crafter-menu'):
        _shared_menu(session, name)
    elif name == 'trial-spawner':
        _trial(session, first)
    elif name in ('vault', 'vault-far'):
        _vault(session, first, name == 'vault-far')
    elif name == 'lectern':
        _lectern(session)
    elif name == 'fall-anvil':
        session.command('setblock 0 102 2 anvil')
        _event(session, first, 1031)
    elif name == 'fall-dripstone':
        session.command('setblock 0 104 2 stone',
                        'setblock 0 103 2 pointed_dripstone[vertical_direction=down,thickness=tip]')
        session.pump(.4)
        session.command('setblock 0 104 2 air')
        _event(session, first, 1045)
    elif name == 'crafter':
        session.command('setblock 0 100 2 crafter[orientation=east_up]'
                        '{Items:[{Slot:0b,id:"minecraft:oak_log",count:1}]}')
        session.pump(.4)
        session.command('setblock 0 101 2 redstone_block')
        _event(session, first, 1049)
        _event(session, first, 2010, data=5)
        session.command('setblock 0 101 2 air')
        session.pump(.6)
        session.command('setblock 0 101 2 redstone_block')
        _event(session, first, 1050)
    elif name == 'brewing':
        session.command('setblock 0 100 2 brewing_stand',
                        'item replace block 0 100 2 container.0 with potion[potion_contents={potion:"minecraft:water"}]',
                        'item replace block 0 100 2 container.3 with nether_wart',
                        'item replace block 0 100 2 container.4 with blaze_powder')
        _event(session, first, 1035, timeout=27)
    else:
        raise ValueError(name)
    session.check_chat()
    session.pump(.25)
