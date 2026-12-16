"""Два наблюдателя проверяют свободное падение и первый контакт с камнем."""
import io
import math
import struct
from smoke import read_varint


# Показания двух отдельных оригинальных серверов. Сдвиги Y в 1/4096 блока.
FALL = (0, -957, -3733, -6347, -8806, -11121, -13300, -15350, -17280, -19097, -20806, -22416)
# Высота над камнем, число относительных сдвигов, интервал последнего шага 26.3.
LANDINGS = {
    0: (1, 3), 1: (2, 3), 2: (3, 3), 3: (4, 3), 4: (4, 2), 5: (5, 1),
    6: (5, 2), 7: (5, 3), 8: (6, 1), 9: (6, 2), 10: (6, 3), 11: (7, 1),
    12: (7, 1), 16: (8, 2), 19: (9, 1), 23: (9, 3), 24: (10, 1), 28: (10, 3),
    30: (11, 1), 31: (11, 2), 32: (11, 2), 33: (11, 3), 34: (12, 1), 36: (12, 2), 39: (12, 3),
}
SPAWN = [1.5, 132., 2.5]


def movement(version, name, data):
    if name not in ('rel_entity_move', 'entity_move_look') or version not in (774, 777):
        raise ValueError('ожидался относительный шаг 774 или 777')
    stream = io.BytesIO(data)
    ticks = None
    try:
        if version == 777:
            flags = read_varint(stream.read)
            if flags >> 1 > 1:
                raise ValueError('в пробе ожидается одиночный шаг')
            ground = flags & 1
            if flags >> 1:
                ticks = read_varint(stream.read)
        delta = struct.unpack('>hhh', stream.read(6))
        angles = struct.unpack('>bb', stream.read(2)) if name == 'entity_move_look' else None
        if version == 774:
            ground, = struct.unpack('>B', stream.read(1))
    except (EOFError, struct.error) as error:
        raise ValueError('обрезан пакет движения') from error
    if ground > 1 or stream.read():
        raise ValueError('неверные флаги или хвост пакета движения')
    return ticks, delta, ground, angles


def check_ground(peer, row, at, ticks, spectator):
    if row['name'] != 'sync_entity_position':
        raise ValueError(f'{peer.name} пропущен первый контакт с землёй в {at}')
    data = bytes.fromhex(row['movement_hex'])
    xyz = struct.pack('>ddd', at[0], 100., at[2])
    if peer.version == 777:
        expected = bytes([1, 1]) + xyz + bytes([ticks])
    else:
        expected = xyz + struct.pack('>ddd', 0., -0.0784000015258789, 0.)
    if len(data) != len(expected) + 9 or data[:-9] != expected or data[-1] != 1:
        raise ValueError(f'{peer.name} неверное приземление с {at}, получено {data.hex()}')
    angles = struct.unpack('>ff', data[-9:-1])
    if not all(map(math.isfinite, angles)) or (spectator and angles != (0., 0.)):
        raise ValueError(f'{peer.name} неожиданный поворот при приземлении {angles}')


def check_fall(peer, records, at=SPAWN, spectator=False):
    size, ticks = LANDINGS[at[1] - 100]
    births = [i for i, row in enumerate(records)
              if row['name'] == 'spawn_entity' and row['position'] == at]
    if len(births) != 1:
        raise ValueError(f'{peer.name} ожидался один моб в точке вызова, найдено {len(births)}')
    index, = births
    if records[index]['entity_type'] != 30:
        raise ValueError(f'{peer.name} в точке {at} появилась не корова')
    entity = records[index]['entity']
    moves = [r for r in records[index+1:] if r.get('entity') == entity and 'movement_hex' in r]
    if len(moves) <= size:
        raise ValueError(f'{peer.name} слишком мало шагов падения с {at}, получено {len(moves)}')
    for i, (row, dy) in enumerate(zip(moves[:size], FALL[:size], strict=True)):
        tick = 3 if peer.version == 777 and i else None
        actual = movement(peer.version, row['name'], bytes.fromhex(row['movement_hex']))
        if actual[:3] != (tick, (0, dy, 0), 0):
            raise ValueError(f'{peer.name} шаг {i} ожидались {tick} и Y={dy}, получено {actual}')
    check_ground(peer, moves[size], at, ticks, spectator)
    return entity, moves[:size]


def run_fall(session, matrix=False):
    points = [SPAWN]
    if matrix:
        points = [[-5.5 + 3*(i % 5), 100 + y, -5.5 + 3*(i // 5)] for i, y in enumerate(LANDINGS)]
        session.command(*(f'gamemode spectator {p.name}' for p in session.clients),
                        'fill -6 99 -6 8 99 8 stone', 'fill -6 100 -6 8 144 8 air')
        session.check_chat()
        session.pump(.4)
    else:
        session.command('fill -2 100 1 4 136 5 air')
    offsets = [len(c.records) for c in session.clients]
    session.command(*(f'summon cow {x} {y} {z} {{Silent:1b,Age:-24000}}' for x, y, z in points))
    targets = {tuple(at) for at in points}

    # Дожидаемся самих пакетов даже на нагруженном сервере. Обе записи
    # сохраняем и при тайм-ауте, чтобы было видно, где пропала сущность.
    def landed(peer, start):
        born, touched = set(), set()
        for r in peer.records[start:]:
            if r['name'] == 'spawn_entity' and tuple(r['position']) in targets:
                born.add(r['entity'])
            elif r['name'] == 'sync_entity_position' and r['entity'] in born:
                touched.add(r['entity'])
        return len(touched) == len(targets)

    def ready():
        return all(landed(p, start) for p, start in zip(session.clients, offsets, strict=True))

    try:
        session.pump(8, ready)
        session.check_chat()
    finally:
        for peer, start in zip(session.clients, offsets, strict=True):
            session.report.setdefault('fall', {})[peer.name] = [
                r for r in peer.records[start:] if r['name'] == 'spawn_entity' or 'movement_hex' in r]
    seen = []
    for peer, start in zip(session.clients, offsets, strict=True):
        records = peer.records[start:]
        view = {}
        for at in points:
            entity, moves = check_fall(peer, records, at, matrix)
            if entity in view:
                raise ValueError(f'{peer.name} разные коровы имеют общий номер {entity}')
            view[entity] = (at, [movement(peer.version, r['name'], bytes.fromhex(r['movement_hex']))[1:]
                                 for r in moves])
        seen.append(view)
    if len(seen) != 2 or seen[0] != seen[1]:
        raise ValueError('наблюдатели видят разное падение')
