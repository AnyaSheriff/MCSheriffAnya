"""Шаги свободного падения перед приземлением. Два наблюдателя одной коровы."""
import io
import struct
from smoke import read_varint


# Y в 1/4096 блока, обычное падение в mob-timed-fall-777 и mob-final-fall-777.
FALL = (0, -957, -3733, -6347, -8806, -11121, -13300, -15350)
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


def check_fall(peer, records):
    births = [i for i, row in enumerate(records)
              if row['name'] == 'spawn_entity' and row['position'] == SPAWN]
    if len(births) != 1:
        raise ValueError(f'{peer.name} ожидался один моб в точке вызова, найдено {len(births)}')
    index, = births
    entity = records[index]['entity']
    moves = [r for r in records[index+1:] if r.get('entity') == entity and 'movement_hex' in r]
    if len(moves) < len(FALL):
        raise ValueError(f'{peer.name} слишком мало шагов падения {len(moves)}')
    for i, (row, dy) in enumerate(zip(moves, FALL)):
        tick = 3 if peer.version == 777 and i else None
        actual = movement(peer.version, row['name'], bytes.fromhex(row['movement_hex']))
        if actual[:3] != (tick, (0, dy, 0), 0):
            raise ValueError(f'{peer.name} шаг {i} ожидались {tick} и Y={dy}, получено {actual}')
    return entity, moves[:len(FALL)]


def run_fall(session):
    offsets = [len(c.records) for c in session.clients]
    session.command('fill -2 100 1 4 136 5 air', 'summon cow 1.5 132 2.5 {Silent:1b,Age:-24000}')
    session.pump(2)
    session.check_chat()
    seen = []
    for peer, start in zip(session.clients, offsets, strict=True):
        records = peer.records[start:]
        session.report.setdefault('fall', {})[peer.name] = [
            r for r in records if r['name'] == 'spawn_entity' or 'movement_hex' in r]
        entity, moves = check_fall(peer, records)
        seen.append((entity, [movement(peer.version, r['name'], bytes.fromhex(r['movement_hex']))[1:] for r in moves]))
    if len(seen) != 2 or seen[0] != seen[1]:
        raise ValueError('наблюдатели видят разное падение')
